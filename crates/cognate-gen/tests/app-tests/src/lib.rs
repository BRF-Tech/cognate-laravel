//! See `Cargo.toml`: tests only.
#![cfg(test)]

mod api_not_found;
mod api_pages;
mod api_resources;
mod band_skills;
mod bridge_form;
mod coupon_rolls;
mod driver_values;
mod error_pages;
mod http_settings;
mod in_rule;
mod input_types;
mod json_flags;
mod ledger_pages;
mod loom_values;
mod named_connections;
mod null_answers;
mod observed_writes;
mod parcel_counts;
mod parcel_forms;
mod redirect_flash;
mod request_merge;
mod row_routes;
mod rules;
mod sail_pages;
mod server_zone;
mod skein_values;
mod stalled_body;
mod symfony_page;
mod tenant_connections;
mod tenant_jobs;
mod tenant_relations;
mod text_keys;
mod typed_reads;
mod validate_order;
mod written_models;

/// The golden routes-app as its `main` builds it, with `APP_DEBUG` off and `env` on top.
fn routes_app(env: &[(&str, &str)]) -> laravel::Application {
    let golden = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/routes-app");
    routes_app_in(golden.as_ref(), env)
}

/// The fixture's app with its files in `base`.
fn routes_app_in(base: &std::path::Path, env: &[(&str, &str)]) -> laravel::Application {
    app::configure()
        .for_testing(base)
        .with_envs([
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
        ])
        .with_envs(env.iter().copied())
        .create()
}
