//! What a workspace settled about its files, and how much of its room is used.
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use domain::{FileKind, FileRules, FileUse, Quality, UserId, WorkspaceId, can_change_file_rules};
use protocol::FileSettings;

use crate::{
    api::ApiError,
    audit::{self, Kind},
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
};

pub(super) async fn rules(tx: &mut Tx) -> Result<FileRules, DbError> {
    let stored = sqlx::query!(
        "SELECT quality, max_bytes, kinds, trash_days, space_bytes FROM file_settings"
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(stored) = stored else {
        return Ok(FileRules::default());
    };
    let kinds = stored
        .kinds
        .map(|kinds| kinds.iter().map(|kind| FileKind::parse(kind)).collect())
        .map(|kinds: Option<Vec<FileKind>>| kinds.ok_or(DbError::Stored("file kind")))
        .transpose()?;
    Ok(FileRules {
        quality: Quality::parse(&stored.quality).ok_or(DbError::Stored("picture quality"))?,
        max_bytes: stored.max_bytes,
        kinds,
        trash_days: stored.trash_days,
        space_bytes: stored.space_bytes,
    })
}

/// What is used already; the whole space is only added up when `rules` limit it.
pub(super) async fn used(tx: &mut Tx, rules: &FileRules, user: UserId) -> Result<FileUse, DbError> {
    let hour = sqlx::query_scalar!(
        r#"SELECT COALESCE(sum(size), 0)::bigint AS "bytes!" FROM attachments
           WHERE uploader_id = $1 AND created_at > now() - interval '1 hour'"#,
        user.as_uuid()
    )
    .fetch_one(&mut **tx)
    .await?;
    let space = if rules.space_bytes.is_some() {
        // What is in the folder counts once, however many files hold it.
        sqlx::query_scalar!(
            r#"SELECT ((SELECT COALESCE(sum(size), 0) FROM file_contents)
                   + (SELECT COALESCE(sum(size), 0) FROM attachments WHERE content IS NULL)
               )::bigint AS "bytes!""#
        )
        .fetch_one(&mut **tx)
        .await?
    } else {
        0
    };
    Ok(FileUse { space, hour })
}

/// `GET /workspaces/{workspace}/file-settings`: every member may know what they can upload.
pub(crate) async fn settings(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
) -> Result<Json<FileSettings>, ApiError> {
    let mut tx = db::begin_read(&state.pool, workspace).await?;
    db::acting(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    let rules = rules(&mut tx).await?;
    Ok(Json(FileSettings {
        largest: rules.largest(state.files.largest()),
        copies: state.files.folder.is_some(),
        rules,
    }))
}

/// `PUT /workspaces/{workspace}/file-settings`.
pub(crate) async fn change_settings(
    State(state): State<AppState>,
    session: Authenticated,
    Path(workspace): Path<WorkspaceId>,
    Json(new): Json<FileRules>,
) -> Result<StatusCode, ApiError> {
    let mut tx = db::begin_write(&state.pool, workspace).await?;
    let (actor, _) = db::acting(&mut tx, session.user, Some(session.id))
        .await?
        .ok_or(ApiError::NotMember)?;
    if !can_change_file_rules(&actor) {
        return Err(ApiError::Forbidden);
    }
    new.check()
        .map_err(|_| ApiError::Invalid("file settings"))?;
    let old = rules(&mut tx).await?;
    if old == new {
        return Ok(StatusCode::NO_CONTENT);
    }
    let kinds: Option<Vec<String>> = new
        .kinds
        .as_ref()
        .map(|kinds| kinds.iter().map(|kind| kind.name().to_owned()).collect());
    sqlx::query!(
        "INSERT INTO file_settings (workspace_id, quality, max_bytes, kinds, trash_days, \
             space_bytes) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (workspace_id) DO UPDATE SET quality = EXCLUDED.quality, \
             max_bytes = EXCLUDED.max_bytes, kinds = EXCLUDED.kinds, \
             trash_days = EXCLUDED.trash_days, space_bytes = EXCLUDED.space_bytes",
        workspace.as_uuid(),
        new.quality.name(),
        new.max_bytes,
        kinds.as_deref(),
        new.trash_days,
        new.space_bytes
    )
    .execute(&mut *tx)
    .await?;
    let what = if old.trash_days == new.trash_days {
        "changed the settings for files".to_owned()
    } else {
        format!(
            "changed the settings for files; removed files are now erased after {} days",
            new.trash_days
        )
    };
    audit::record(&mut tx, workspace, session.by(), Kind::Security, &what).await?;
    tx.commit().await?;
    if old.quality != new.quality
        && let Some(folder) = &state.files.folder
    {
        // Copies of the old quality are never asked for again.
        super::store::remove_folder(&folder.of("copies", workspace)).await;
    }
    Ok(StatusCode::NO_CONTENT)
}
