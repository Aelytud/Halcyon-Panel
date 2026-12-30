//! Halcyon HTTP + WebSocket API (`/api/v1/*`). Middleware, authentication (`/api/v1/auth/*`),
//! health and metrics come from `kronos-http` / `kronos-auth`; this crate adds the domain
//! routes and maps the signed-in user to Halcyon's database RBAC ([`actor::CurrentUser`]).

// The OpenAPI document is one large json! literal.
#![recursion_limit = "512"]

pub mod actor;
pub mod audit;
pub mod authentik;
pub mod directory;
pub mod dns_sync;
pub mod domains;
pub mod error;
pub mod game_query;
pub mod game_settings;
pub mod networking;
pub mod openapi;
pub mod players;
pub mod quotas;
pub mod rbac_store;
pub mod reconciler;
pub mod routes;
pub mod state;
pub mod tokens;

pub use openapi::openapi_document;
pub use routes::router;
pub use state::AppState;
pub use tokens::PostgresTokenVerifier;
