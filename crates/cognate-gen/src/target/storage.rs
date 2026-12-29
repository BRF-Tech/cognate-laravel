//! Laravel's served local disks for laravel-rust 0.1.4: `src/http/handlers/storage.rs`, one
//! `ServeFile` and one `ReceiveFile` handler per disk over `templates/laravel-rust/storage.rs`.
//! laravel-rust 0.1.4 serves a disk only from a mount, with its own signature scheme
//! (`laravel-rust-http-0.1.4/src/storage/web.rs`: an `operation` query parameter, an absolute
//! payload) and headers (`nosniff`, its own CSP, byte ranges), so PHP's signed URLs would fail
//! there and the answers would differ; the handlers follow the PHP code instead.

use std::fmt::Write as _;

use super::laravel_rust::HEADER;
use crate::ir::App;
use crate::names::string_literal as lit;

const RUNTIME: &str = include_str!("../../templates/laravel-rust/storage.rs");

/// The hashing crates in every app's `Cargo.toml`, pinned to the versions laravel-rust's own tree
/// locks (no second copy of any): src/route_check.rs signs the route check's answer (HMAC-SHA256,
/// base64), and `hash('sha256', ..)` in a translated body and the served disks' URL signatures
/// use them too.
pub const HASH_DEPENDENCIES: &str = "# src/route_check.rs (the route check's signed answer), `hash('sha256', ..)` and the served\n# disks' URL signatures (src/http/handlers/storage.rs): the versions laravel-rust's tree locks.\nbase64 = \"=0.23.1\"\nhex = \"=0.4.3\"\nhmac = \"=0.13.0\"\nsha2 = \"=0.11.3\"\n";

pub fn module(app: &App) -> String {
    let mut s = format!(
        "{HEADER}\n//! Laravel's served local disks (`'serve' => true` in config/filesystems.php).\n\n"
    );
    for d in &app.disks {
        let konst = crate::names::ident(&d.name).to_ascii_uppercase();
        let f = crate::names::ident(&d.name);
        let _ = writeln!(
            s,
            "/// The `{name}` disk{public}: {routes}.\npub const {konst}: ServedDisk = ServedDisk {{\n    name: {lname},\n    uri: {uri},\n    root: {root},\n    public: {p},\n    upload_from_input: {ui},\n    expires_fallback: {ef},\n    signature_must_be_text: {st},\n    expires_must_be_text: {et},\n    expires_once: {eo},\n}};\n\n/// `ServeFile` for the `{name}` disk.\npub async fn serve_{f}(request: Request) -> laravel::Result<Response> {{\n    serve_file(&{konst}, request).await\n}}\n\n/// `ReceiveFile` for the `{name}` disk.\npub async fn receive_{f}(request: Request) -> laravel::Result<Response> {{\n    receive_file(&{konst}, request).await\n}}\n",
            name = d.name,
            public = if d.public { " (visibility public)" } else { "" },
            routes = d
                .routes
                .iter()
                .map(|r| format!("`{r}`"))
                .collect::<Vec<_>>()
                .join(", "),
            lname = lit(&d.name),
            uri = lit(&d.mount),
            root = lit(&d.root),
            p = d.public,
            ui = d.upload_from_input,
            ef = d.expires_fallback,
            st = d.signature_must_be_text,
            et = d.expires_must_be_text,
            eo = d.expires_once,
        );
    }
    s.push_str(RUNTIME);
    s
}
