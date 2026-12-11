//! Loomis server: HTTP API, WebSocket sync, jobs and integrations.

mod auth;
mod config;
mod db;
mod http;

pub use auth::OidcProvider;
pub use config::{Config, ConfigError};
pub use db::{CreatedIssue, DbError, NewIssue, bootstrap, connect, create_issue, migrate};
pub use http::serve;
