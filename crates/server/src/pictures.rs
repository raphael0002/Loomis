//! Pictures of people and of workspaces: what is sent is opened, made a square and written anew at
//! one small size, so nothing of the sent file itself is ever handed out.
use std::io::Cursor;

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use domain::{
    Actor, PictureId, UserId, WORKSPACE_EMOJI_MAX, WORKSPACE_LOOKS, WorkspaceId, can_add_emoji,
    can_run_workspace, emoji_name, square_of,
};
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage, imageops::FilterType};
use protocol::{Change, Row};
use tokio::sync::Semaphore;
use uuid::Uuid;

use crate::{
    api::ApiError,
    audit::{self, Kind},
    auth,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    sync::Writer,
};

/// The apps cut and shrink a picture before they send it.
const SENT_MAX_SIDE: u32 = 2048;
/// Room for that side squared, in the largest pixels.
const UNPACKED_MAX: u64 = 70 * 1024 * 1024;
/// Twice what the largest avatar of the apps takes.
const SIDE: u32 = 256;
const QUALITY: f32 = 86.0;
/// One picture takes up to `UNPACKED_MAX` while it is made small; the others wait.
static TURNS: Semaphore = Semaphore::const_new(2);

/// Makes what was sent the picture of the person who sent it, everywhere they are.
pub(crate) async fn set_mine(
    State(state): State<AppState>,
    session: Authenticated,
    sent: Bytes,
) -> Result<Json<PictureId>, ApiError> {
    let bytes = small(sent, cut).await?;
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
    allowed(&state, &session, workspace, can_run_workspace).await?;
    let bytes = small(sent, cut).await?;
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
    allowed(&state, &session, workspace, can_run_workspace).await?;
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

/// Refuses who may not, before any work is done on what they sent. The write asks again.
async fn allowed(
    state: &AppState,
    session: &Authenticated,
    workspace: WorkspaceId,
    may: fn(&Actor) -> bool,
) -> Result<(), ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    let acting = db::acting(&mut tx, session.user, Some(session.id)).await?;
    tx.commit().await?;
    let (actor, _) = acting.ok_or(ApiError::NotMember)?;
    if may(&actor) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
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
    tell(session, workspace, tx, writer).await
}

/// Sends everyone the workspace as it is now.
async fn tell(
    session: &Authenticated,
    workspace: WorkspaceId,
    mut tx: Tx,
    writer: Writer,
) -> Result<StatusCode, ApiError> {
    let row = Row::Workspace(db::workspace_row(&mut tx).await?);
    let by = Some(session.user);
    let entity = workspace.as_uuid();
    let sync_id = db::log_change(&mut tx, workspace, None, by, &row, entity, "update").await?;
    tx.commit().await.map_err(DbError::from)?;
    writer.publish(vec![Change { sync_id, row }]);
    Ok(StatusCode::NO_CONTENT)
}

/// A small picture on a clear ground, for a line of text.
const EMOJI_SIDE: u32 = 128;

/// `PUT /workspaces/{workspace}/emoji/{name}`: adds a picture of the workspace's own under `name`,
/// or changes the one there is.
pub(crate) async fn set_emoji(
    State(state): State<AppState>,
    session: Authenticated,
    Path((workspace, name)): Path<(WorkspaceId, String)>,
    sent: Bytes,
) -> Result<StatusCode, ApiError> {
    let name = emoji_name(&name).map_err(|_| ApiError::Invalid("name"))?;
    allowed(&state, &session, workspace, can_add_emoji).await?;
    let bytes = small(sent, fitted).await?;
    own_emoji(&state, &session, workspace, name, Some(&bytes)).await
}

pub(crate) async fn remove_emoji(
    State(state): State<AppState>,
    session: Authenticated,
    Path((workspace, name)): Path<(WorkspaceId, String)>,
) -> Result<StatusCode, ApiError> {
    allowed(&state, &session, workspace, can_add_emoji).await?;
    own_emoji(&state, &session, workspace, &name, None).await
}

async fn own_emoji(
    state: &AppState,
    session: &Authenticated,
    workspace: WorkspaceId,
    name: &str,
    bytes: Option<&[u8]>,
) -> Result<StatusCode, ApiError> {
    let writer = state.hub.writer(workspace).await;
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    let actor = db::acting(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    if !can_add_emoji(&actor.0) {
        return Err(ApiError::Forbidden);
    }
    let old = sqlx::query_scalar!(
        "DELETE FROM workspace_emoji WHERE name = $1 RETURNING picture_id",
        name
    )
    .fetch_optional(&mut *tx)
    .await?;
    forget(&mut tx, old).await?;
    if let Some(bytes) = bytes {
        let count = sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM workspace_emoji"#)
            .fetch_one(&mut *tx)
            .await?;
        if usize::try_from(count).is_ok_and(|count| count >= WORKSPACE_EMOJI_MAX) {
            return Err(ApiError::Invalid("count"));
        }
        let picture = keep(&mut tx, bytes).await?;
        sqlx::query!(
            "INSERT INTO workspace_emoji (workspace_id, name, picture_id, added_by) \
             VALUES ($1, $2, $3, $4)",
            workspace.as_uuid(),
            name,
            picture.as_uuid(),
            session.user.as_uuid()
        )
        .execute(&mut *tx)
        .await?;
    } else if old.is_none() {
        return Ok(StatusCode::NO_CONTENT);
    }
    tell(session, workspace, tx, writer).await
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
async fn small(sent: Bytes, shape: fn(&DynamicImage) -> RgbaImage) -> Result<Vec<u8>, ApiError> {
    let _turn = TURNS.acquire().await;
    tokio::task::spawn_blocking(move || shrink(&sent, shape))
        .await
        .ok()
        .flatten()
        .ok_or(ApiError::Invalid("picture"))
}

fn shrink(sent: &[u8], shape: fn(&DynamicImage) -> RgbaImage) -> Option<Vec<u8>> {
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
    let small = shape(&image);
    let encoder = webp::Encoder::from_rgba(small.as_raw(), small.width(), small.height());
    Some(encoder.encode(QUALITY).to_vec())
}

/// Cut to a square first: a strip made large enough to fill one would take a gigabyte.
fn cut(image: &DynamicImage) -> RgbaImage {
    let (left, top, side) = square_of(image.width(), image.height(), false);
    let square = image.crop_imm(left, top, side, side);
    square
        .resize_exact(SIDE, SIDE, FilterType::Lanczos3)
        .into_rgba8()
}

/// Whole, in the middle of a square.
fn fitted(image: &DynamicImage) -> RgbaImage {
    let small = image.resize(EMOJI_SIDE, EMOJI_SIDE, FilterType::Lanczos3);
    let mut square = RgbaImage::new(EMOJI_SIDE, EMOJI_SIDE);
    let left = i64::from(EMOJI_SIDE - small.width()) / 2;
    let top = i64::from(EMOJI_SIDE - small.height()) / 2;
    image::imageops::overlay(&mut square, &small.into_rgba8(), left, top);
    square
}

#[cfg(test)]
mod tests;
