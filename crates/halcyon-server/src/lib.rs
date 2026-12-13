//! Halcyon HTTP + WebSocket API (`/api/v1/*`). Middleware, authentication (`/api/v1/auth/*`),
//! health and metrics come from `kronos-http` / `kronos-auth`; this crate adds the domain
//! routes and maps the signed-in user to Halcyon's database RBAC ([`actor::CurrentUser`]).

pub mod actor;
pub mod audit;
pub mod error;
pub mod rbac_store;
pub mod reconciler;
pub mod routes;
pub mod state;

pub use routes::router;
pub use state::AppState;
