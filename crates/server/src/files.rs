//! Attachments over HTTP: upload with a bearer token, ask for a short-lived signed link, then
//! download through it. Links are signed with a key that lives only in this process's memory,
//! so a restart ends every open link.
use std::time::{SystemTime, UNIX_EPOCH};

use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::{
    ATTACHMENT_LINK_SECS, ATTACHMENT_MAX_BYTES, AttachmentId, ChannelId, IssueId, ProjectId,
    UserId, WorkspaceId, attachment_mime,
};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{AttachTo, AttachmentLink, RejectCode};
use serde::Deserialize;
use sha2::Sha256;

use crate::{
    chat,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    mutate::{self, MutationError, NewAttachment},
    view::View,
};

/// Signs download links, and the one-time numbers of a sign-in.
pub(crate) struct Signer {
    keyed: Hmac<Sha256>,
}

impl Signer {
    /// A fresh random key, keyed once at startup.
    pub(crate) fn new() -> std::io::Result<Self> {
        let mut key = [0; 32];
        getrandom::fill(&mut key).map_err(std::io::Error::other)?;
        let keyed = <Hmac<Sha256> as KeyInit>::new_from_slice(&key)
            .map_err(|_| std::io::Error::other("HMAC refused a 32-byte key"))?;
        Ok(Self { keyed })
    }

    fn mac(&self, id: AttachmentId, to: &Bearer) -> Hmac<Sha256> {
        let Bearer {
            workspace,
            user,
            expires,
        } = to;
        self.keyed
            .clone()
            .chain_update(format!("{id}.{workspace}.{user}.{expires}"))
    }

    fn sign(&self, id: AttachmentId, to: &Bearer) -> String {
        URL_SAFE_NO_PAD.encode(self.mac(id, to).finalize().into_bytes())
    }

    /// `text` with a signature, which `opened` finds genuine for as long as this server runs.
    /// Links are signed with the same key, so `text` begins with a word that says what it is.
    pub(crate) fn sealed(&self, text: &str) -> String {
        let tag = self.keyed.clone().chain_update(text).finalize();
        format!("{text}.{}", URL_SAFE_NO_PAD.encode(tag.into_bytes()))
    }

    pub(crate) fn opened<'a>(&self, sealed: &'a str) -> Option<&'a str> {
        let (text, tag) = sealed.rsplit_once('.')?;
        let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
        let mac = self.keyed.clone().chain_update(text);
        mac.verify_slice(&tag).is_ok().then_some(text)
    }

    /// Constant-time check of a link's signature.
    fn verify(&self, id: AttachmentId, to: &Bearer, sig: &str) -> bool {
        URL_SAFE_NO_PAD
            .decode(sig)
            .is_ok_and(|tag| self.mac(id, to).verify_slice(&tag).is_ok())
    }
}

/// Who a link was signed for, and until when, in seconds since 1970.
struct Bearer {
    workspace: WorkspaceId,
    user: UserId,
    expires: i64,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

#[derive(Deserialize)]
pub(crate) struct UploadQuery {
    workspace: WorkspaceId,
    /// Where the file goes, exactly one of these: on an issue, in a project as a document, or to
    /// a channel for the message about to be sent.
    issue: Option<IssueId>,
    project: Option<ProjectId>,
    channel: Option<ChannelId>,
    id: AttachmentId,
    name: String,
}

/// Stores the request body as a file on the issue, or as a project document; the row streams to
/// clients through sync. One for a channel is on nothing until its message is sent.
pub(crate) async fn upload(
    State(state): State<AppState>,
    session: Authenticated,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    let mime = attachment_mime(
        headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
    );
    let to = match (query.issue, query.project, query.channel) {
        (Some(issue), None, None) => AttachTo::Issue(issue),
        (None, Some(project), None) => AttachTo::Project(project),
        (None, None, Some(channel)) => AttachTo::Channel(channel),
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let in_chat = query.channel.is_some();
    if !in_chat && body.len() > ATTACHMENT_MAX_BYTES {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let file = NewAttachment {
        id: query.id,
        to,
        name: query.name,
        mime,
        bytes: body,
    };
    // Strangers never queue on, or add a channel for, a workspace they are not in.
    let mut tx = db::begin_read(&state.pool, query.workspace)
        .await
        .map_err(|error| internal(&error))?;
    View::load(&mut tx, session.user, Some(session.id))
        .await
        .map_err(|error| internal(&error))?
        .ok_or(StatusCode::FORBIDDEN)?;
    tx.commit()
        .await
        .map_err(|error| internal(&DbError::from(error)))?;
    // Nobody is told of a chat file before its message, so it takes no turn among the writers.
    let writer = if in_chat {
        None
    } else {
        Some(state.hub.writer(query.workspace).await)
    };
    match mutate::attach(&state.pool, query.workspace, session.user, file).await {
        Ok(changes) => {
            if let Some(writer) = writer {
                writer.publish(changes);
            }
            Ok(StatusCode::CREATED)
        }
        Err(MutationError::Rejected(code)) => Err(rejected(code)),
        Err(MutationError::Db(error)) => {
            // The commit may still have landed: every socket resyncs.
            if let Some(writer) = writer {
                writer.resync();
            }
            Err(internal(&error))
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct LinkQuery {
    workspace: WorkspaceId,
}

/// Signs a link, good for `ATTACHMENT_LINK_SECS`, to a live attachment the caller can see.
pub(crate) async fn link(
    State(state): State<AppState>,
    session: Authenticated,
    Path(id): Path<AttachmentId>,
    Query(query): Query<LinkQuery>,
) -> Result<Json<AttachmentLink>, StatusCode> {
    let workspace = query.workspace;
    let mut tx = db::begin_read(&state.pool, workspace)
        .await
        .map_err(|error| internal(&error))?;
    let view = View::load(&mut tx, session.user, Some(session.id))
        .await
        .map_err(|error| internal(&error))?
        .ok_or(StatusCode::FORBIDDEN)?;
    let allowed = may_have(&mut tx, &view, id)
        .await
        .map_err(|error| internal(&error))?;
    tx.commit()
        .await
        .map_err(|error| internal(&DbError::from(error)))?;
    // An attachment in a project or channel the caller cannot see does not exist for them.
    if !allowed {
        return Err(StatusCode::NOT_FOUND);
    }
    let (user, expires) = (
        session.user,
        now_secs().saturating_add(ATTACHMENT_LINK_SECS),
    );
    let bearer = Bearer {
        workspace,
        user,
        expires,
    };
    let sig = state.signer.sign(id, &bearer);
    Ok(Json(AttachmentLink {
        path: format!("/files/{id}?w={workspace}&u={user}&e={expires}&s={sig}"),
    }))
}

/// Whether `view`'s member may have the bytes of a live attachment.
async fn may_have(tx: &mut Tx, view: &View, id: AttachmentId) -> Result<bool, DbError> {
    let project = sqlx::query_scalar!(
        r#"SELECT project_id AS "project_id!" FROM attachments
           WHERE id = $1 AND archived_at IS NULL AND project_id IS NOT NULL"#,
        id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await?;
    match project {
        Some(project) => Ok(view.sees_project(ProjectId::from_uuid(project))),
        None => chat::may_have_file(tx, view, id).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct FileQuery {
    w: WorkspaceId,
    u: UserId,
    e: i64,
    s: String,
}

/// Serves a file through a signed link, if whoever asked for the link may still have it: always as
/// a download, never rendered by the browser.
pub(crate) async fn download(
    State(state): State<AppState>,
    Path(id): Path<AttachmentId>,
    Query(query): Query<FileQuery>,
) -> Result<Response, StatusCode> {
    let bearer = Bearer {
        workspace: query.w,
        user: query.u,
        expires: query.e,
    };
    if query.e < now_secs() || !state.signer.verify(id, &bearer, &query.s) {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut tx = db::begin_read(&state.pool, query.w)
        .await
        .map_err(|error| internal(&error))?;
    let view = View::load(&mut tx, query.u, None)
        .await
        .map_err(|error| internal(&error))?
        .ok_or(StatusCode::FORBIDDEN)?;
    let allowed = may_have(&mut tx, &view, id)
        .await
        .map_err(|error| internal(&error))?;
    if !allowed {
        return Err(StatusCode::NOT_FOUND);
    }
    let found = sqlx::query!(
        "SELECT a.filename, a.mime, b.bytes FROM attachments a \
         JOIN attachment_blobs b ON b.attachment_id = a.id \
         WHERE a.id = $1 AND a.archived_at IS NULL",
        id.as_uuid()
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(|error| internal(&DbError::from(error)))?
    .ok_or(StatusCode::NOT_FOUND)?;
    tx.commit()
        .await
        .map_err(|error| internal(&DbError::from(error)))?;
    let octets = HeaderValue::from_static("application/octet-stream");
    let content_type = HeaderValue::from_str(&found.mime).unwrap_or(octets);
    // Stored names hold no quotes or control characters; the RFC 5987 form carries the rest.
    let ascii: String = found
        .filename
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    let disposition = format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
        percent(&found.filename)
    );
    let disposition =
        HeaderValue::from_str(&disposition).unwrap_or(HeaderValue::from_static("attachment"));
    let headers = [
        (header::CONTENT_TYPE, content_type),
        (header::CONTENT_DISPOSITION, disposition),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox"),
        ),
        (
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        ),
    ];
    Ok((headers, found.bytes).into_response())
}

/// RFC 3986 percent-encoding of everything but unreserved characters.
fn percent(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn rejected(code: RejectCode) -> StatusCode {
    match code {
        RejectCode::Forbidden => StatusCode::FORBIDDEN,
        RejectCode::NotFound => StatusCode::NOT_FOUND,
        RejectCode::Conflict => StatusCode::CONFLICT,
        RejectCode::Invalid | RejectCode::VersionTooOld | RejectCode::Unknown => {
            StatusCode::BAD_REQUEST
        }
    }
}

fn internal(error: &dyn std::fmt::Display) -> StatusCode {
    tracing::error!(%error, "attachment request failed");
    StatusCode::INTERNAL_SERVER_ERROR
}
