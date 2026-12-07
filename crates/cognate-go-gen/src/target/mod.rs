//! Targets: the code Cognate's `ir::App` becomes, pinned to one Laravel Go release. Only this
//! layer knows Laravel Go's API; a new release adds a target next to this one, and the facts,
//! the IR and the report stay. Laid out like Cognate's `cognate-gen/src/target/`, so a merge
//! moves the files as they are.

mod errors_0_2;
mod handlers_0_2;
mod inputs_0_2;
pub mod laravel_go_0_2;
mod models_0_2;
mod routes_0_2;
mod services_0_2;
mod views_0_2;
