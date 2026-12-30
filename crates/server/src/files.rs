//! Files over HTTP: upload with a bearer token, and fetch one, a smaller copy of it or a page of
//! it, each time asking again whether the caller may have it. A browser gets a short-lived signed
//! link instead, signed with a key that lives only in this process's memory, so a restart ends
//! every open link.
use std::{
    io::{self, SeekFrom},
    sync::{Arc, LazyLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json,
    body::{Body, BodyDataStream, Bytes},
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use domain::{
    ATTACHMENT_LINK_SECS, AttachmentId, ChannelId, FILE_HEAD, FILE_MAX_BYTES, FileKind,
    FileRefusal, FolderId, IssueId, ProjectId, UserId, WorkspaceId, attachment_name, file_type,
    has_copies, has_words, may_store,
};
use futures_util::{StreamExt, stream};
use hmac::{Hmac, KeyInit, Mac};
use protocol::{AttachTo, AttachmentLink, FileCopy, FileDetails, FileState, RejectCode};
use serde::Deserialize;
use sha2::Sha256;
use sqlx::PgPool;
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt},
    sync::Semaphore,
};

use crate::{
    chat,
    db::{self, DbError, Tx},
    http::{AppState, Authenticated},
    limit::{PREVIEWS, Shares, UPLOADED},
    mutate::{self, MutationError, NewAttachment},
    view::View,
};

mod engine;
mod helper;
mod manage;
mod pages;
mod pictures;
mod reader;
mod rules;
mod search;
mod store;
mod words;
mod work;

pub(crate) use engine::enter;
pub(crate) use manage::{empty_trash, list, totals};
pub use reader::help;
pub(crate) use rules::{change_settings, settings};
pub(crate) use search::{question, search};
pub use store::{FileStore, SpaceLimits, StoreError};
pub(crate) use store::{Held, Received, Sha};
pub use work::run_due_file_work;
pub(crate) use work::{Gone, erase, erase_trash, trashed_folders, work};

use self::{
    engine::{Wish, sha, store_failure},
    helper::{HelperError, copy_name},
    store::{Folder, PIECE, hex},
};

/// How long an upload may send nothing before it is given up, and how long it may take: the apps
/// themselves give up after five minutes.
const SILENCE: Duration = Duration::from_secs(60);
const UPLOAD_TIME: Duration = Duration::from_mins(6);
/// So many files of one person are received at once. Others of theirs wait, unread.
const UPLOADS_EACH: usize = 2;
/// Room in memory, in MiB, for files on their way to the database. Those that find none wait.
const HELD_MIB: usize = 192;
static HELD: Semaphore = Semaphore::const_new(HELD_MIB);
/// After so many pages of a PDF that cannot be shown no other is tried for a day.
const PAGES_REFUSED: usize = 3;
/// A piece of a file in the database.
const DB_PIECE: i32 = 128 * 1024;

/// Files are entered one after the other in each workspace.
static ENTERING: LazyLock<Shares<WorkspaceId>> = LazyLock::new(|| Shares::new(1));
static UPLOADS: LazyLock<Shares> = LazyLock::new(|| Shares::new(UPLOADS_EACH));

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
    /// Where the file goes, exactly one of these: on an issue, in a project as a document, in one
    /// of its folders, or to a channel for the message about to be sent.
    issue: Option<IssueId>,
    project: Option<ProjectId>,
    folder: Option<FolderId>,
    channel: Option<ChannelId>,
    id: AttachmentId,
    name: String,
}

/// Stores the request body as a file on the issue, or as a project document; the row streams to
/// clients through sync. One for a channel is on nothing until its message is sent.
///
/// Refuses with 400 a program, 413 a file that is too large, 415 a kind the workspace does not
/// allow, 429 more than one person may upload in an hour, and 507 when there is no room.
pub(crate) async fn upload(
    State(state): State<AppState>,
    session: Authenticated,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Body,
) -> Result<StatusCode, StatusCode> {
    let to = match (query.issue, query.project, query.folder, query.channel) {
        (Some(issue), None, None, None) => AttachTo::Issue(issue),
        (None, Some(project), None, None) => AttachTo::Project(project),
        (None, None, Some(folder), None) => AttachTo::Folder(folder),
        (None, None, None, Some(channel)) => AttachTo::Channel(channel),
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    let mut body = body.into_data_stream();
    let stored = take(&state, &session, query, to, &headers, &mut body).await;
    if stored.is_err() {
        tokio::spawn(let_finish(body));
    }
    stored
}

/// Reads on for a while after a refusal. A connection that closes while the app still sends
/// is broken to it, and it would never see why the file was refused.
async fn let_finish(mut body: BodyDataStream) {
    let largest = usize::try_from(FILE_MAX_BYTES).unwrap_or(usize::MAX);
    let read = async {
        let mut size = 0_usize;
        while let Some(Ok(piece)) = body.next().await {
            size = size.saturating_add(piece.len());
            if size > largest {
                break;
            }
        }
    };
    tokio::time::timeout(SILENCE, read).await.ok();
}

async fn take(
    state: &AppState,
    session: &Authenticated,
    query: UploadQuery,
    to: AttachTo,
    headers: &HeaderMap,
    body: &mut BodyDataStream,
) -> Result<StatusCode, StatusCode> {
    let workspace = query.workspace;
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let declared = header(header::CONTENT_LENGTH)
        .and_then(|length| length.parse().ok())
        .unwrap_or(0);
    // Strangers never queue on, or send a file to, a workspace they are not in; and what cannot
    // be stored is refused before it is sent.
    let largest = admit(state, workspace, session, None, declared).await?;
    let turns = UPLOADS.of(session.user);
    let _turn = turns.acquire().await.or_500()?;
    let _held = if state.files.folder.is_none() {
        let most = if declared > 0 {
            declared.min(largest)
        } else {
            largest
        };
        let mib = u32::try_from(most / (1024 * 1024) + 1).or_500()?;
        Some(HELD.acquire_many(mib).await.or_500()?)
    } else {
        None
    };
    let receiving = receive(state, body, largest);
    let received = tokio::time::timeout(UPLOAD_TIME, receiving)
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)??;
    let name = attachment_name(&query.name);
    let is = file_type(&name, &received.head, header(header::CONTENT_TYPE));
    // Again, now that it is known what it is. One after the other, or uploads that end together
    // would pass a limit together.
    let entering = ENTERING.of(workspace);
    let _entering = entering.acquire().await.or_500()?;
    let size = received.size;
    admit(state, workspace, session, Some(is.kind), received.size).await?;
    let file = NewAttachment {
        id: query.id,
        to,
        name,
        is,
        content: received,
    };
    // Nobody is told of a chat file before its message, so it takes no turn among the writers.
    let writer = if query.channel.is_some() {
        None
    } else {
        Some(state.hub.writer(workspace).await)
    };
    match mutate::attach(&state.pool, workspace, session.user, file).await {
        Ok(changes) => {
            if let Some(writer) = writer {
                writer.publish(changes);
            }
            UPLOADED.spend(session.user, size);
            if let Some(folder) = &state.files.folder {
                folder.helper.news.notify_one();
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

/// Checks that the caller is a member and that a file of `size` bytes, of `kind` once that is
/// known, may be stored. Returns how large it may be.
async fn admit(
    state: &AppState,
    workspace: WorkspaceId,
    session: &Authenticated,
    kind: Option<FileKind>,
    size: i64,
) -> Result<i64, StatusCode> {
    let mut tx = db::begin_read(&state.pool, workspace).await.or_500()?;
    View::load(&mut tx, session.user, Some(session.id))
        .await
        .or_500()?
        .ok_or(StatusCode::FORBIDDEN)?;
    let mut rules = rules::rules(&mut tx).await.or_500()?;
    let share = state.files.share().await;
    rules.space_bytes = Some(rules.space_bytes.map_or(share, |own| own.min(share)));
    let used = rules::used(&mut tx, &rules, session.user).await.or_500()?;
    tx.commit().await.or_500()?;
    if kind.is_none() {
        rules.kinds = None;
    }
    let server = state.files.largest();
    may_store(&rules, server, kind.unwrap_or(FileKind::Other), size, used).map_err(|refusal| {
        match refusal {
            FileRefusal::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            FileRefusal::Kind => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            FileRefusal::Space => StatusCode::INSUFFICIENT_STORAGE,
            FileRefusal::Hour => StatusCode::TOO_MANY_REQUESTS,
        }
    })?;
    if !UPLOADED.has(session.user, size) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    // What was received already is on the disk of the folder, and counted by it.
    let counted = kind.is_some() && state.files.folder.is_some();
    if !counted && !state.files.has_room(&state.pool, size).await.or_500()? {
        tracing::error!("an upload is refused: too little room is left for files");
        return Err(StatusCode::INSUFFICIENT_STORAGE);
    }
    Ok(rules.largest(server))
}

/// Takes the body piece by piece, so a large file never fills the memory. Whatever goes wrong,
/// what came so far is removed.
async fn receive(
    state: &AppState,
    body: &mut BodyDataStream,
    largest: i64,
) -> Result<Received, StatusCode> {
    let mut incoming = state.files.receive().await.or_500()?;
    let mut checked = 0;
    loop {
        let piece = tokio::time::timeout(SILENCE, body.next())
            .await
            .map_err(|_| StatusCode::REQUEST_TIMEOUT)?;
        let Some(piece) = piece else { break };
        // The connection broke.
        let piece = piece.map_err(|_| StatusCode::BAD_REQUEST)?;
        incoming.write(&piece).await.or_500()?;
        if incoming.size > largest {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        // Others fill the disk at the same time, and not every upload says how long it is.
        if incoming.size - checked > ROOM_EVERY {
            checked = incoming.size;
            if !state.files.has_room(&state.pool, 0).await.or_500()? {
                return Err(StatusCode::INSUFFICIENT_STORAGE);
            }
        }
    }
    incoming.finish().await.or_500()
}

/// How often, in bytes, an upload looks whether there is still room.
const ROOM_EVERY: i64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
pub(crate) struct WorkspaceQuery {
    workspace: WorkspaceId,
}

/// Signs a link, good for `ATTACHMENT_LINK_SECS`, to a live attachment the caller can see.
pub(crate) async fn link(
    State(state): State<AppState>,
    session: Authenticated,
    Path(id): Path<AttachmentId>,
    Query(query): Query<WorkspaceQuery>,
) -> Result<Json<AttachmentLink>, StatusCode> {
    let workspace = query.workspace;
    find(&state, workspace, session.user, Some(session.id), id).await?;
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

/// A file as it is stored.
struct Found {
    id: AttachmentId,
    name: String,
    mime: String,
    size: u64,
    /// Which content in the folder; `None` while it is in the database.
    content: Option<Sha>,
}

/// A live file that `user` may have, and the transaction it was found in. One in a project or
/// channel they cannot see does not exist for them.
async fn find(
    state: &AppState,
    workspace: WorkspaceId,
    user: UserId,
    session: Option<uuid::Uuid>,
    id: AttachmentId,
) -> Result<(Tx, Found), StatusCode> {
    let mut tx = db::begin_read(&state.pool, workspace).await.or_500()?;
    let view = View::load(&mut tx, user, session)
        .await
        .or_500()?
        .ok_or(StatusCode::FORBIDDEN)?;
    if !may_have(&mut tx, &view, id).await.or_500()? {
        return Err(StatusCode::NOT_FOUND);
    }
    let found = sqlx::query!(
        "SELECT filename, mime, size, content FROM attachments \
         WHERE id = $1 AND archived_at IS NULL",
        id.as_uuid()
    )
    .fetch_optional(&mut *tx)
    .await
    .or_500()?
    .ok_or(StatusCode::NOT_FOUND)?;
    let found = Found {
        id,
        name: found.filename,
        mime: found.mime,
        size: u64::try_from(found.size).or_500()?,
        content: found.content.as_deref().map(sha).transpose().or_500()?,
    };
    Ok((tx, found))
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
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let bearer = Bearer {
        workspace: query.w,
        user: query.u,
        expires: query.e,
    };
    if query.e < now_secs() || !state.signer.verify(id, &bearer, &query.s) {
        return Err(StatusCode::FORBIDDEN);
    }
    let (tx, found) = find(&state, query.w, query.u, None, id).await?;
    original(&state, tx, query.w, &found, &headers, "private, no-store").await
}

/// `GET /attachments/{id}/file?workspace=`: the file itself, whole or a range of it.
pub(crate) async fn file(
    State(state): State<AppState>,
    session: Authenticated,
    Path(id): Path<AttachmentId>,
    Query(query): Query<WorkspaceQuery>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let workspace = query.workspace;
    let (tx, found) = find(&state, workspace, session.user, Some(session.id), id).await?;
    original(&state, tx, workspace, &found, &headers, ASK_AGAIN).await
}

/// An app may keep what it got, but asks each time whether it still may show it.
const ASK_AGAIN: &str = "private, no-cache";

/// `GET /attachments/{id}/copy?workspace=&size=&square=&page=`: a picture made smaller, or a page
/// of a PDF. 415 when there is none to be had, 503 when it is not ready yet: then ask again.
pub(crate) async fn copy(
    State(state): State<AppState>,
    session: Authenticated,
    Path(id): Path<AttachmentId>,
    Query(query): Query<WorkspaceQuery>,
    Query(copy): Query<FileCopy>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let workspace = query.workspace;
    let (mut tx, found) = find(&state, workspace, session.user, Some(session.id), id).await?;
    let Some(folder) = &state.files.folder else {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    };
    let Some(content) = found.content else {
        if folder.damaged().contains(&id.as_uuid()) {
            return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        // Still on its way out of the database.
        return Ok(not_yet());
    };
    let quality = rules::rules(&mut tx).await.or_500()?.quality;
    let about = sqlx::query!(
        "SELECT kind, picture, pages FROM file_contents WHERE sha256 = $1",
        &content[..]
    )
    .fetch_one(&mut *tx)
    .await
    .or_500()?;
    let kind = FileKind::parse(&about.kind).unwrap_or(FileKind::Other);
    let copy = match (kind, about.picture.as_str()) {
        (FileKind::Picture, "waiting" | "ready") => FileCopy { page: None, ..copy },
        (FileKind::Pdf, "waiting") => return Ok(not_yet()),
        (FileKind::Pdf, "ready") => {
            let page = copy.page.unwrap_or(1);
            let pages = about.pages.and_then(|pages| u32::try_from(pages).ok());
            if page == 0 || pages.is_none_or(|pages| page > pages) {
                return Err(StatusCode::NOT_FOUND);
            }
            FileCopy {
                page: Some(page),
                ..copy
            }
        }
        _ => return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE),
    };
    let name = copy_name(copy, quality);
    let place = folder.copies(workspace, &content).join(&name);
    let refused = place.with_extension("none");
    if !tokio::fs::try_exists(&place).await.or_500()? {
        let given_up = kind == FileKind::Pdf && store::refusals(&place).await >= PAGES_REFUSED;
        if given_up || store::is_refused(&refused).await {
            return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        // Nothing is read from the database while a helper runs.
        tx.commit().await.or_500()?;
        if !folder.has_room_for_copies().await {
            return Err(StatusCode::INSUFFICIENT_STORAGE);
        }
        let Some(mine) = PREVIEWS.take(session.user).await else {
            return Ok(not_yet());
        };
        let wish = Wish {
            kind,
            quality,
            copies: vec![copy],
            words: false,
            limit: helper::COPY_LIMIT,
        };
        let (pool, folder, place) = (state.pool.clone(), Arc::clone(folder), place.clone());
        // Goes on when whoever asked leaves: a file that takes too long must be known for it.
        let making = tokio::spawn(async move {
            let _mine = mine;
            make_copy(
                &pool,
                &folder,
                (workspace, content),
                wish,
                (&place, &refused),
            )
            .await
        });
        if !making.await.or_500()?? {
            return Ok(not_yet());
        }
        tx = db::begin_read(&state.pool, workspace).await.or_500()?;
    }
    let made = File::open(&place).await.or_500()?;
    let size = made.metadata().await.or_500()?.len();
    if size == 0 {
        // The original is no larger.
        return original(&state, tx, workspace, &found, &headers, ASK_AGAIN).await;
    }
    tx.commit().await.or_500()?;
    let about = About {
        name: format!("{}.webp", found.name),
        mime: "image/webp".to_owned(),
        tag: format!("\"{}-{name}\"", hex(&content)),
        cache: ASK_AGAIN,
    };
    send(Source::Disk(made), size, &about, &headers)
        .await
        .or_500()
}

/// Has the helper make a copy at `place`, unless there is one or `refused` says it cannot be. Whether
/// it is there now; if not, it may be when asked again.
async fn make_copy(
    pool: &PgPool,
    folder: &Folder,
    (workspace, content): (WorkspaceId, Sha),
    wish: Wish,
    (place, refused): (&std::path::Path, &std::path::Path),
) -> Result<bool, StatusCode> {
    let Ok(turn) = folder.helper.turn().await else {
        return Ok(false);
    };
    // Whoever had the turn before may have asked for the same.
    if tokio::fs::try_exists(place).await.or_500()? {
        return Ok(true);
    }
    if store::is_refused(refused).await {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let kind = wish.kind;
    match folder.make(&turn, workspace, &content, wish).await {
        Ok(_) => Ok(true),
        Err(error @ (HelperError::Unreadable | HelperError::Broken)) => {
            // Remembered for a day, or everyone who opens it would hold up the others.
            store::mark(refused).await.or_500()?;
            if kind == FileKind::Picture && matches!(error, HelperError::Unreadable) {
                store_failure(pool, workspace, &content).await.or_500()?;
            }
            Err(StatusCode::UNSUPPORTED_MEDIA_TYPE)
        }
        Err(HelperError::Busy) => Ok(false),
        Err(error @ HelperError::Io(_)) => Err(internal(&error)),
    }
}

/// Says to ask again in a moment.
fn not_yet() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::RETRY_AFTER, "2")],
    )
        .into_response()
}

/// `GET /attachments/{id}/details?workspace=`: what is known about a file.
pub(crate) async fn details(
    State(state): State<AppState>,
    session: Authenticated,
    Path(id): Path<AttachmentId>,
    Query(query): Query<WorkspaceQuery>,
) -> Result<Json<FileDetails>, StatusCode> {
    let (mut tx, found) = find(&state, query.workspace, session.user, Some(session.id), id).await?;
    let Some(content) = found.content else {
        let head = sqlx::query_scalar!(
            r#"SELECT substring(bytes FROM 1 FOR $2) AS "head!" FROM attachment_blobs
               WHERE attachment_id = $1"#,
            id.as_uuid(),
            i32::try_from(FILE_HEAD).unwrap_or(i32::MAX)
        )
        .fetch_optional(&mut *tx)
        .await
        .or_500()?
        .unwrap_or_default();
        let is = file_type(&found.name, &head, Some(&found.mime));
        // In a server without a folder this stays so.
        let state = |has: bool| match &state.files.folder {
            Some(folder) if has && folder.damaged().contains(&id.as_uuid()) => FileState::Failed,
            Some(_) if has => FileState::Waiting,
            _ => FileState::Never,
        };
        return Ok(Json(FileDetails {
            kind: is.kind,
            size: found.size,
            copies: state(has_copies(is.kind, &is.mime)),
            words: state(has_words(is.kind)),
            width: None,
            height: None,
            pages: None,
            located: false,
        }));
    };
    let about = sqlx::query!(
        "SELECT kind, picture, words, width, height, pages, located FROM file_contents \
         WHERE sha256 = $1",
        &content[..]
    )
    .fetch_one(&mut *tx)
    .await
    .or_500()?;
    let number = |stored: Option<i32>| stored.and_then(|number| u32::try_from(number).ok());
    let kind = FileKind::parse(&about.kind).unwrap_or(FileKind::Other);
    // Copies that are there at once would tell that somebody else has the same file.
    let shared = sqlx::query_scalar!(
        r#"SELECT a.created_at > now() - interval '30 seconds' AND EXISTS (
               SELECT 1 FROM attachments o
               WHERE o.content = a.content AND o.id <> a.id AND o.uploader_id <> a.uploader_id
                 AND o.created_at < a.created_at) AS "shared!"
           FROM attachments a WHERE a.id = $1"#,
        id.as_uuid()
    )
    .fetch_one(&mut *tx)
    .await
    .or_500()?;
    if shared {
        let state = |has| {
            if has {
                FileState::Waiting
            } else {
                FileState::Never
            }
        };
        return Ok(Json(FileDetails {
            kind,
            size: found.size,
            copies: state(has_copies(kind, &found.mime)),
            words: state(has_words(kind)),
            width: None,
            height: None,
            pages: None,
            located: false,
        }));
    }
    Ok(Json(FileDetails {
        kind,
        size: found.size,
        copies: progress(&about.picture),
        words: progress(&about.words),
        width: number(about.width),
        height: number(about.height),
        pages: number(about.pages),
        located: about.located,
    }))
}

fn progress(stored: &str) -> FileState {
    match stored {
        "waiting" => FileState::Waiting,
        "ready" => FileState::Ready,
        "cut" => FileState::Cut,
        "empty" => FileState::Empty,
        "none" => FileState::Never,
        _ => FileState::Failed,
    }
}

/// Sends a stored file as it was uploaded.
async fn original(
    state: &AppState,
    mut tx: Tx,
    workspace: WorkspaceId,
    found: &Found,
    headers: &HeaderMap,
    cache: &'static str,
) -> Result<Response, StatusCode> {
    let opened = match (&state.files.folder, &found.content) {
        (Some(folder), Some(content)) => open(folder, workspace, content).await.or_500()?,
        _ => None,
    };
    let (source, size, tag) = if let (Some(file), Some(content)) = (opened, &found.content) {
        tx.commit().await.or_500()?;
        (Source::Disk(file), found.size, hex(content))
    } else {
        // It is there yet, or still: files moved to the folder stay in the database for now.
        let size = sqlx::query_scalar!(
            r#"SELECT octet_length(bytes) AS "size!" FROM attachment_blobs WHERE attachment_id = $1"#,
            found.id.as_uuid()
        )
        .fetch_optional(&mut *tx)
        .await
        .or_500()?;
        tx.commit().await.or_500()?;
        let Some(size) = size else {
            tracing::error!(id = %found.id, "a file is missing from the files folder");
            return Err(StatusCode::NOT_FOUND);
        };
        let size = u64::try_from(size).or_500()?;
        let stored = Source::Database(state.pool.clone(), workspace, found.id);
        (stored, size, found.id.to_string())
    };
    let about = About {
        name: found.name.clone(),
        mime: found.mime.clone(),
        tag: format!("\"{tag}\""),
        cache,
    };
    send(source, size, &about, headers).await.or_500()
}

async fn open(folder: &Folder, workspace: WorkspaceId, content: &Sha) -> io::Result<Option<File>> {
    match File::open(folder.file(workspace, content)).await {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

enum Source {
    Database(PgPool, WorkspaceId, AttachmentId),
    Disk(File),
}

struct About {
    name: String,
    mime: String,
    /// Names this very content, quotes included.
    tag: String,
    cache: &'static str,
}

/// Which part of a file is asked for.
#[derive(Debug, PartialEq, Eq)]
enum Part {
    Whole,
    /// From the first number up to, but without, the second.
    Range(u64, u64),
    Outside,
}

/// Reads a `Range` header. Only one range is served; asking for several, or in another way, gets
/// the whole file, as the standard allows.
fn part(header: &str, size: u64) -> Part {
    let Some((from, to)) = header
        .strip_prefix("bytes=")
        .and_then(|range| range.trim().split_once('-'))
    else {
        return Part::Whole;
    };
    let (from, end) = match (from.parse::<u64>(), to.parse::<u64>()) {
        (Ok(from), Ok(to)) if from <= to => (from, to.saturating_add(1).min(size)),
        (Ok(from), Err(_)) if to.is_empty() => (from, size),
        (Err(_), Ok(last)) if from.is_empty() => {
            if last == 0 {
                return Part::Outside;
            }
            (size.saturating_sub(last), size)
        }
        _ => return Part::Whole,
    };
    if from < end {
        Part::Range(from, end)
    } else {
        Part::Outside
    }
}

/// Answers with a file, always as a download that no browser runs.
async fn send(
    source: Source,
    size: u64,
    about: &About,
    headers: &HeaderMap,
) -> io::Result<Response> {
    let asked = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let text = |value: &str| HeaderValue::from_str(value).map_err(io::Error::other);
    // Stored names hold no quotes or control characters; the RFC 5987 form carries the rest.
    let ascii: String = about
        .name
        .chars()
        .map(|c| if c.is_ascii() { c } else { '_' })
        .collect();
    let disposition = format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
        percent(&about.name)
    );
    let fixed = [
        (header::ETAG, text(&about.tag)?),
        (header::CACHE_CONTROL, HeaderValue::from_static(about.cache)),
        (header::ACCEPT_RANGES, HeaderValue::from_static("bytes")),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox"),
        ),
        (
            header::CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposition).unwrap_or(HeaderValue::from_static("attachment")),
        ),
        (
            header::CONTENT_TYPE,
            HeaderValue::from_str(&about.mime)
                .unwrap_or(HeaderValue::from_static("application/octet-stream")),
        ),
    ];
    let same = |tags: &str| tags.split(',').any(|tag| tag.trim() == about.tag);
    if asked(header::IF_NONE_MATCH).is_some_and(same) {
        return Ok((StatusCode::NOT_MODIFIED, fixed).into_response());
    }
    let range = asked(header::RANGE)
        // Only a range of the content that the app already has a part of.
        .filter(|_| asked(header::IF_RANGE).is_none_or(|tag| tag == about.tag))
        .map_or(Part::Whole, |range| part(range, size));
    let (status, from, end) = match range {
        Part::Whole => (StatusCode::OK, 0, size),
        Part::Range(from, end) => (StatusCode::PARTIAL_CONTENT, from, end),
        Part::Outside => {
            let of = [(header::CONTENT_RANGE, text(&format!("bytes */{size}"))?)];
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, of).into_response());
        }
    };
    let body = match source {
        Source::Database(pool, workspace, id) => {
            Body::from_stream(stored_pieces(pool, (workspace, id), from, end))
        }
        Source::Disk(mut file) => {
            file.seek(SeekFrom::Start(from)).await?;
            Body::from_stream(pieces(file, end - from))
        }
    };
    let mut answer = (status, fixed, body).into_response();
    let sent = answer.headers_mut();
    sent.insert(header::CONTENT_LENGTH, HeaderValue::from(end - from));
    if status == StatusCode::PARTIAL_CONTENT {
        let last = end - 1;
        sent.insert(
            header::CONTENT_RANGE,
            text(&format!("bytes {from}-{last}/{size}"))?,
        );
    }
    Ok(answer)
}

/// A file in the database from `from` up to `end`, piece by piece. Each is read when the one before
/// is sent: a slow reader holds neither the file nor a connection.
fn stored_pieces(
    pool: PgPool,
    (workspace, id): (WorkspaceId, AttachmentId),
    from: u64,
    end: u64,
) -> impl futures_util::Stream<Item = io::Result<Bytes>> {
    stream::try_unfold((pool, from), move |(pool, from)| async move {
        if from >= end {
            return Ok(None);
        }
        let left = i32::try_from(end - from).unwrap_or(i32::MAX);
        let first = i32::try_from(from + 1).map_err(io::Error::other)?;
        let read = async {
            let mut tx = db::begin_read(&pool, workspace).await?;
            let piece = sqlx::query_scalar!(
                r#"SELECT substring(bytes FROM $2 FOR $3) AS "piece!" FROM attachment_blobs
                   WHERE attachment_id = $1"#,
                id.as_uuid(),
                first,
                left.min(DB_PIECE)
            )
            .fetch_optional(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok::<_, DbError>(piece.unwrap_or_default())
        };
        let piece = read.await.map_err(io::Error::other)?;
        if piece.is_empty() {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        let next = from + u64::try_from(piece.len()).map_err(io::Error::other)?;
        Ok(Some((Bytes::from(piece), (pool, next))))
    })
}

/// The next `left` bytes of a file, piece by piece.
fn pieces(file: File, left: u64) -> impl futures_util::Stream<Item = io::Result<Bytes>> {
    stream::try_unfold((file, left), |(mut file, left)| async move {
        if left == 0 {
            return Ok(None);
        }
        let mut piece = Vec::with_capacity(usize::try_from(left).unwrap_or(PIECE).min(PIECE));
        let most = left.min(u64::try_from(PIECE).unwrap_or(left));
        let read = (&mut file).take(most).read_to_end(&mut piece).await?;
        let read = u64::try_from(read).unwrap_or(0);
        if read == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        Ok(Some((Bytes::from(piece), (file, left - read))))
    })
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
    tracing::error!(%error, "file request failed");
    StatusCode::INTERNAL_SERVER_ERROR
}

/// Logs what went wrong and answers 500.
trait OrInternal<T> {
    fn or_500(self) -> Result<T, StatusCode>;
}

impl<T, E: std::fmt::Display> OrInternal<T> for Result<T, E> {
    fn or_500(self) -> Result<T, StatusCode> {
        self.map_err(|error| internal(&error))
    }
}

#[cfg(test)]
mod tests;
