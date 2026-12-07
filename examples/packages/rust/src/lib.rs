//! The package matrix's Laravel Rust app: every package call goes through the PHP adapters
//! `cargo cognate bridge adapters` generated from `cognate/bridge-adapters.json`, with the typed
//! clients `cargo cognate bridge generate` wrote in `php`; `/auth` (laravel/socialite's redirect)
//! is forwarded to PHP whole.

use laravel::foundation::ApplicationBuilder;
use cognate::{BridgeConfig, PhpBridgeServiceProvider};

/// The generated clients: `cargo cognate bridge generate --schema ... --out src/php`.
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
            routing.routes(move |route| cognate::forward_routes(route, &forwarded));
        })
}
