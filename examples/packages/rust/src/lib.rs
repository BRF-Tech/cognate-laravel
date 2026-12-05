//! The package matrix's Laravel Rust app: every package call goes through the PHP adapters
//! `cargo phrust bridge adapters` generated from `phrust/bridge-adapters.json`, with the typed
//! clients `cargo phrust bridge generate` wrote in `php`; `/auth` (laravel/socialite's redirect)
//! is forwarded to PHP whole.

use laravel::foundation::ApplicationBuilder;
use phrust::{BridgeConfig, PhpBridgeServiceProvider};

/// The generated clients: `cargo phrust bridge generate --schema ... --out src/php`.
#[rustfmt::skip]
pub mod php;

/// The application, before `create` or `run`.
pub fn configure() -> ApplicationBuilder {
    laravel::Application::configure()
        .with_providers(|providers| {
            providers.add(PhpBridgeServiceProvider::expecting(php::SCHEMA_DIGEST));
        })
        .with_routing(|routing, config| {
            let forwarded = config.section::<BridgeConfig>().forward.clone();
            routing.routes(move |route| phrust::forward_routes(route, &forwarded));
        })
}
