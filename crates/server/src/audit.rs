//! The audit log: who changed access, and who opened private data. Rows are only ever added.
use std::{
    convert::Infallible,
    future::ready,
    net::{IpAddr, SocketAddr},
};

use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{header, request::Parts},
};
use domain::{UserId, WorkspaceId};
pub(crate) use protocol::AuditKind as Kind;
use uuid::Uuid;

use crate::{
    db::{DbError, Tx},
    limit,
};

/// Longest entry kept; names and addresses in one are cut to fit.
const WHAT_MAX: usize = 400;

/// Who did something, and the sign-in they did it from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct By {
    pub(crate) user: UserId,
    pub(crate) session: Option<Uuid>,
}

/// Where a request came from: its address, and the app that sent it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Origin {
    pub(crate) ip: Option<IpAddr>,
    pub(crate) app: String,
}

/// Longest name of an app kept.
const APP_MAX: usize = 120;

impl<S: Sync> FromRequestParts<S> for Origin {
    type Rejection = Infallible;

    fn from_request_parts(
        parts: &mut Parts,
        _: &S,
    ) -> impl Future<Output = Result<Self, Infallible>> + Send {
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>();
        let app = parts.headers.get(header::USER_AGENT);
        let app = app.and_then(|app| app.to_str().ok()).unwrap_or_default();
        ready(Ok(Self {
            ip: peer.map(|peer| limit::client_ip(peer.0, &parts.headers)),
            app: app.chars().take(APP_MAX).collect(),
        }))
    }
}

impl Origin {
    /// The address as it is stored.
    pub(crate) fn address(&self) -> Option<String> {
        self.ip.map(|ip| ip.to_string())
    }
}

/// Adds an entry in the transaction of what it tells about, so neither happens without the other.
/// `by` is `None` when nobody signed in did it.
pub(crate) async fn record(
    tx: &mut Tx,
    workspace: WorkspaceId,
    by: impl Into<Option<By>>,
    kind: Kind,
    what: &str,
) -> Result<(), DbError> {
    let by = by.into();
    let what: String = what.chars().take(WHAT_MAX).collect();
    sqlx::query!(
        r#"INSERT INTO audit_log (id, workspace_id, actor_id, kind, what, device, ip, app,
                                  provider, session_id)
           SELECT $1::uuid, $2::uuid, $3::uuid, $4::text, $5::text,
                  COALESCE(left(s.device_name, 100), ''), s.ip, COALESCE(s.app, ''), s.provider,
                  s.id
           FROM (SELECT) one LEFT JOIN sessions s ON s.id = $6"#,
        Uuid::now_v7(),
        workspace.as_uuid(),
        by.map(|by| by.user.as_uuid()),
        kind.name(),
        what,
        by.and_then(|by| by.session)
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
