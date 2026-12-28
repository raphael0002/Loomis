//! Pictures of people and of workspaces: what is sent is opened, cut to a square and written anew at
//! one small size, so nothing of the sent file itself is ever handed out.
use std::io::Cursor;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use domain::{PictureId, UserId, WORKSPACE_LOOKS, WorkspaceId, can_run_workspace};
use image::{ImageFormat, ImageReader, Limits, imageops::FilterType};
use protocol::{Change, Row};
use uuid::Uuid;

use crate::{
    api::ApiError,
    audit::{self, Kind},
    auth,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
};

/// The apps cut and shrink a picture before they send it.
const SENT_MAX_SIDE: u32 = 2048;
/// Room for that side squared, in the largest pixels.
const UNPACKED_MAX: u64 = 70 * 1024 * 1024;
/// Twice what the largest avatar of the apps takes.
const SIDE: u32 = 256;
const QUALITY: f32 = 86.0;

/// Makes what was sent the picture of the person who sent it, everywhere they are.
pub(crate) async fn set_mine(
    State(state): State<AppState>,
    session: Authenticated,
    sent: Bytes,
) -> Result<Json<PictureId>, ApiError> {
    let bytes = small(sent).await?;
    let mut tx = state.pool.begin().await?;
    let id = keep(&mut tx, &bytes).await?;
    wear(&mut tx, session.user, Some(id)).await?;
    tx.commit().await?;
    auth::announce(&state.pool, &state.hub, session.user, None).await;
    Ok(Json(id))
}

pub(crate) async fn remove_mine(
    State(state): State<AppState>,
    session: Authenticated,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.pool.begin().await?;
    wear(&mut tx, session.user, None).await?;
    tx.commit().await?;
    auth::announce(&state.pool, &state.hub, session.user, None).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes what was sent the workspace's picture.
pub(crate) async fn set_workspace(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    sent: Bytes,
) -> Result<StatusCode, ApiError> {
    let bytes = small(sent).await?;
    dress(&state, &session, workspace, Dress::Picture(&bytes)).await
}

/// Takes the workspace's picture away, for the look numbered `look`.
pub(crate) async fn set_look(
    State(state): State<AppState>,
    session: Authenticated,
    Path((workspace, look)): Path<(WorkspaceId, u8)>,
) -> Result<StatusCode, ApiError> {
    if look >= WORKSPACE_LOOKS {
        return Err(ApiError::Invalid("look"));
    }
    dress(&state, &session, workspace, Dress::Look(look)).await
}

/// A picture by its number, which only people who are shown it have.
pub(crate) async fn picture(
    State(state): State<AppState>,
    _session: Authenticated,
    Path(id): Path<PictureId>,
) -> Result<impl IntoResponse, ApiError> {
    let bytes = sqlx::query_scalar!("SELECT bytes FROM pictures WHERE id = $1", id.as_uuid())
        .fetch_optional(&state.pool)
        .await?
        .ok_or(ApiError::NotFound)?;
    let headers = [
        (header::CONTENT_TYPE, "image/webp"),
        // Another picture has another number.
        (
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    Ok((headers, bytes))
}

enum Dress<'a> {
    Picture(&'a [u8]),
    Look(u8),
}

async fn dress(
    state: &AppState,
    session: &Authenticated,
    workspace: WorkspaceId,
    dress: Dress<'_>,
) -> Result<StatusCode, ApiError> {
    let writer = state.hub.writer(workspace).await;
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    let actor = db::acting(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    if !can_run_workspace(&actor.0) {
        return Err(ApiError::Forbidden);
    }
    let (picture, look, what) = match dress {
        Dress::Picture(bytes) => {
            let id = keep(&mut tx, bytes).await?;
            (Some(id), None, "Changed the workspace’s picture")
        }
        Dress::Look(look) => (None, Some(i16::from(look)), "Changed the workspace’s look"),
    };
    let old = sqlx::query_scalar!(
        r#"UPDATE workspaces w SET picture_id = $1, look = COALESCE($2, w.look)
           FROM workspaces old WHERE w.id = $3 AND old.id = w.id
           RETURNING old.picture_id AS "old?""#,
        picture.map(PictureId::as_uuid),
        look,
        workspace.as_uuid()
    )
    .fetch_one(&mut *tx)
    .await?;
    forget(&mut tx, old).await?;
    audit::record(&mut tx, workspace, session.by(), Kind::Security, what).await?;
    let row = Row::Workspace(db::workspace_row(&mut tx).await?);
    let by = Some(session.user);
    let entity = workspace.as_uuid();
    let sync_id = db::log_change(&mut tx, workspace, None, by, &row, entity, "update").await?;
    tx.commit().await.map_err(DbError::from)?;
    writer.publish(vec![Change { sync_id, row }]);
    Ok(StatusCode::NO_CONTENT)
}

async fn keep(tx: &mut Tx, bytes: &[u8]) -> Result<PictureId, DbError> {
    let id = PictureId::from_uuid(Uuid::now_v7());
    sqlx::query!(
        "INSERT INTO pictures (id, bytes) VALUES ($1, $2)",
        id.as_uuid(),
        bytes
    )
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

async fn wear(tx: &mut Tx, user: UserId, picture: Option<PictureId>) -> Result<(), DbError> {
    let old = sqlx::query_scalar!(
        r#"UPDATE users u SET picture_id = $1 FROM users old WHERE u.id = $2 AND old.id = u.id
           RETURNING old.picture_id AS "old?""#,
        picture.map(PictureId::as_uuid),
        user.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    forget(tx, old).await
}

/// Nobody is shown a picture that was replaced.
async fn forget(tx: &mut Tx, old: Option<Uuid>) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM pictures WHERE id = $1", old)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// What was sent, as the apps show it.
async fn small(sent: Bytes) -> Result<Vec<u8>, ApiError> {
    tokio::task::spawn_blocking(move || shrink(&sent))
        .await
        .ok()
        .flatten()
        .ok_or(ApiError::Invalid("picture"))
}

fn shrink(sent: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(sent))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(SENT_MAX_SIDE);
    limits.max_image_height = Some(SENT_MAX_SIDE);
    limits.max_alloc = Some(UNPACKED_MAX);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let small = image
        .resize_to_fill(SIDE, SIDE, FilterType::Lanczos3)
        .into_rgba8();
    let encoder = webp::Encoder::from_rgba(small.as_raw(), SIDE, SIDE);
    Some(encoder.encode(QUALITY).to_vec())
}
