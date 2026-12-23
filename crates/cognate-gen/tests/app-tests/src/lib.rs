//! See `Cargo.toml`: tests only.
#![cfg(test)]

mod api_not_found;
mod api_pages;
mod api_resources;
mod driver_values;
mod http_settings;
mod in_rule;
mod ledger_pages;
mod redirect_flash;
mod row_routes;
mod rules;
mod stalled_body;
mod symfony_page;
mod validate_order;

/// The golden routes-app as its `main` builds it, with `APP_DEBUG` off and `env` on top.
fn routes_app(env: &[(&str, &str)]) -> laravel::Application {
    app::configure()
        .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/routes-app"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
        ])
        .with_envs(env.iter().copied())
        .create()
}
