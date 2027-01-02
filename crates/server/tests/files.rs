//! Files in a folder of the server, with the smaller copies and the words made of them.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::{
    fmt::Write as _,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, start_files,
    state_in,
};
use domain::{
    AttachmentId, ChannelId, ChannelKind, FileKind, FileRules, FolderId, IssueId, MessageId,
    ProjectId, ProjectRole, Quality, StatusCategory, Visibility, WorkspaceId,
};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use protocol::{
    AttachmentRow, FileDetails, FileHits, FileListing, FileSearch, FileSettings, FileShare,
    FileSort, FileState, FileTotals, FolderRow, ListedFiles, Op, RejectCode, Row,
};
use reqwest::{Response, header};
use server::{FileStore, StoreError, bootstrap, run_due_file_work, run_due_jobs};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

/// A folder that goes with the test.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("loomis-store-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn files(&self) -> Vec<PathBuf> {
        all_in(&self.0.join("files"))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn all_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                all_in(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

// Other checkouts build into the same target folder, so a copy of this one can be named instead.
fn helper() -> PathBuf {
    std::env::var_os("LOOMIS_TEST_SERVER")
        .map_or_else(|| env!("CARGO_BIN_EXE_loomis-server").into(), PathBuf::from)
}

async fn open(pool: &PgPool, dir: &Dir) -> Result<FileStore, StoreError> {
    FileStore::open(pool, Some(dir.0.clone()), helper()).await
}

struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: Client,
    token: String,
    project: ProjectId,
    issue: IssueId,
}

async fn fixture(pool: PgPool, files: FileStore) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start_files(pool.clone(), None, files).await.0;
    let token = session(&pool, ada).await;
    let mut owner = Client::connect(&server, workspace, &token).await;
    owner.hello(0).await;
    let (project, issue) = new_ids();
    owner
        .ack(project_op(project, "WEB", Visibility::Private))
        .await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    owner.ack(issue_op(issue, project, todo, "Login")).await;
    Fixture {
        pool,
        server,
        workspace,
        owner,
        token,
        project,
        issue,
    }
}

impl Fixture {
    fn url(&self, name: &str, query: &[(&str, String)]) -> reqwest::Url {
        let mut query = query.to_vec();
        query.push(("workspace", self.workspace.to_string()));
        reqwest::Url::parse_with_params(&format!("{}/{name}", self.server.http), &query).unwrap()
    }

    async fn upload_to(&self, to: (&str, String), name: &str, bytes: &[u8]) -> (u16, AttachmentId) {
        let id = AttachmentId::from_uuid(Uuid::now_v7());
        let query = [("id", id.to_string()), ("name", name.to_owned()), to];
        let answer = reqwest::Client::new()
            .post(self.url("attachments", &query))
            .bearer_auth(&self.token)
            .body(bytes.to_vec())
            .send()
            .await
            .unwrap();
        (answer.status().as_u16(), id)
    }

    async fn upload(&self, name: &str, bytes: &[u8]) -> AttachmentId {
        let to = ("project", self.project.to_string());
        let (status, id) = self.upload_to(to, name, bytes).await;
        assert_eq!(status, 201, "{name}");
        id
    }

    async fn get_as(
        &self,
        token: &str,
        id: AttachmentId,
        what: &str,
        query: &[(&str, String)],
        headers: &[(header::HeaderName, &str)],
    ) -> Response {
        let mut asked = reqwest::Client::new()
            .get(self.url(&format!("attachments/{id}/{what}"), query))
            .bearer_auth(token);
        for (name, value) in headers {
            asked = asked.header(name, *value);
        }
        asked.send().await.unwrap()
    }

    async fn file(&self, id: AttachmentId) -> Vec<u8> {
        let answer = self.get_as(&self.token, id, "file", &[], &[]).await;
        assert_eq!(answer.status(), 200);
        answer.bytes().await.unwrap().to_vec()
    }

    async fn copy(&self, id: AttachmentId, query: &[(&str, &str)]) -> Response {
        let query: Vec<(&str, String)> = query
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()))
            .collect();
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            let answer = self.get_as(&self.token, id, "copy", &query, &[]).await;
            if answer.status() != 503 || Instant::now() > until {
                return answer;
            }
            assert_eq!(answer.headers()[header::RETRY_AFTER], "2");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn details(&self, id: AttachmentId) -> FileDetails {
        let answer = self.get_as(&self.token, id, "details", &[], &[]).await;
        assert_eq!(answer.status(), 200);
        answer.json().await.unwrap()
    }

    /// The details once nothing about the file is waiting any more.
    async fn settled(&self, id: AttachmentId) -> FileDetails {
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            let details = self.details(id).await;
            let waits = |state| state == FileState::Waiting;
            if !waits(details.copies) && !waits(details.words) {
                return details;
            }
            assert!(Instant::now() < until, "{details:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn exec(&self, sql: &str) {
        scoped_exec(&self.pool, self.workspace, sql, &[]).await;
    }

    async fn one<T>(&self, sql: &'static str) -> T
    where
        T: Send + Unpin + for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
    {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar(sql).fetch_one(&mut *tx).await.unwrap()
    }

    async fn put_rules(&self, token: &str, rules: &FileRules) -> u16 {
        let path = format!("workspaces/{}/file-settings", self.workspace);
        reqwest::Client::new()
            .put(format!("{}/{path}", self.server.http))
            .bearer_auth(token)
            .json(rules)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    async fn settings(&self, token: &str) -> FileSettings {
        let path = format!("workspaces/{}/file-settings", self.workspace);
        reqwest::Client::new()
            .get(format!("{}/{path}", self.server.http))
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }
}

fn picture(width: u32, height: u32) -> Vec<u8> {
    let image = RgbImage::from_fn(width, height, |x, y| {
        let shade = |n: u32| u8::try_from(n % 251).unwrap();
        Rgb([shade(x * 7 + y), shade(y * 5), shade(x + y * 3)])
    });
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::from(image)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn size_of(copy: &[u8]) -> (u32, u32) {
    let copy = image::load_from_memory_with_format(copy, ImageFormat::WebP).unwrap();
    (copy.width(), copy.height())
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_is_kept_once_in_the_folder_and_served_whole_or_in_part(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let bytes: Vec<u8> = (0..700_000_u32).map(|n| n.to_le_bytes()[1]).collect();
    let first = f.upload("a.bin", &bytes).await;
    let (status, second) = f
        .upload_to(("issue", f.issue.to_string()), "again.bin", &bytes)
        .await;
    assert_eq!(status, 201);

    let mut name = String::new();
    for byte in Sha256::digest(&bytes) {
        write!(name, "{byte:02x}").unwrap();
    }
    let place = dir.0.join("files").join(f.workspace.to_string());
    assert_eq!(dir.files(), [place.join(&name[..2]).join(&name)]);
    assert_eq!(all_in(&dir.0.join("incoming")).len(), 0);
    assert_eq!(
        f.one::<i64>("SELECT count(*) FROM attachment_blobs").await,
        0
    );
    assert_eq!(f.file(first).await, bytes);
    assert_eq!(f.file(second).await, bytes);

    // The link that browsers use still works.
    let link: serde_json::Value = f
        .get_as(&f.token, first, "link", &[], &[])
        .await
        .json()
        .await
        .unwrap();
    let path = link["path"].as_str().unwrap();
    let answer = reqwest::get(format!("{}{path}", f.server.http))
        .await
        .unwrap();
    assert_eq!(answer.headers()[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(answer.bytes().await.unwrap(), bytes);

    let ask = |header, value: &'static str| {
        let f = &f;
        async move {
            f.get_as(&f.token, first, "file", &[], &[(header, value)])
                .await
        }
    };
    let answer = ask(header::RANGE, "bytes=300000-300009").await;
    assert_eq!(answer.status(), 206);
    assert_eq!(
        answer.headers()[header::CONTENT_RANGE],
        "bytes 300000-300009/700000"
    );
    assert_eq!(answer.headers()[header::CONTENT_LENGTH], "10");
    assert_eq!(answer.bytes().await.unwrap(), bytes[300_000..300_010]);
    assert_eq!(ask(header::RANGE, "bytes=700000-").await.status(), 416);
    let tag = format!("\"{name}\"");
    let known = [(header::IF_NONE_MATCH, tag.as_str())];
    let answer = f.get_as(&f.token, first, "file", &[], &known).await;
    assert_eq!(answer.status(), 304);
    let other = [(header::RANGE, "bytes=0-1"), (header::IF_RANGE, "\"old\"")];
    let answer = f.get_as(&f.token, first, "file", &[], &other).await;
    assert_eq!(
        answer.status(),
        200,
        "a part of another content is of no use"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_may_not_see_a_file_gets_nothing_of_it(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let id = f.upload("a.png", &picture(400, 400)).await;
    f.settled(id).await;
    let dana = member(&pool, f.workspace, "dana", "member").await;
    let dana = session(&pool, dana).await;
    let eve = bootstrap(&pool, "eve@example.com", "other", "Other")
        .await
        .unwrap()
        .1;
    let eve = session(&pool, eve).await;
    let small = [("size", "small".to_owned())];
    for what in ["file", "copy", "details"] {
        let ask = |token: String| {
            let f = &f;
            let small = &small;
            async move {
                f.get_as(&token, id, what, small, &[])
                    .await
                    .status()
                    .as_u16()
            }
        };
        assert_eq!(ask(dana.clone()).await, 404, "{what}: a private project");
        assert_eq!(ask(eve.clone()).await, 403, "{what}: another workspace");
        assert_eq!(ask("nothing".into()).await, 401, "{what}");
        assert_eq!(ask(f.token.clone()).await, 200, "{what}");
    }
    f.owner
        .ack(Op::ArchiveAttachment { id, archived: true })
        .await;
    for what in ["file", "copy", "details"] {
        let answer = f.get_as(&f.token, id, what, &small, &[]).await;
        assert_eq!(answer.status(), 404, "{what}: removed");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_upload_that_breaks_off_leaves_nothing(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let url = f.url(
        "attachments",
        &[
            ("id", Uuid::now_v7().to_string()),
            ("name", "half.bin".into()),
            ("project", f.project.to_string()),
        ],
    );
    let address = f.server.http.strip_prefix("http://").unwrap();
    let mut line = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST {}?{} HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {}\r\ncontent-length: 5000000\r\n\r\n",
        url.path(),
        url.query().unwrap(),
        f.token
    );
    line.write_all(head.as_bytes()).await.unwrap();
    line.write_all(&vec![7; 400_000]).await.unwrap();
    let incoming = dir.0.join("incoming");
    let until = Instant::now() + Duration::from_secs(20);
    while all_in(&incoming).is_empty() {
        assert!(Instant::now() < until, "it never began");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(line);
    while !all_in(&incoming).is_empty() {
        assert!(Instant::now() < until, "half a file is left");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(dir.files().len(), 0);
    assert_eq!(f.one::<i64>("SELECT count(*) FROM attachments").await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_folder_that_is_not_this_databases_is_refused(pool: PgPool) {
    let (dir, other) = (Dir::new(), Dir::new());
    open(&pool, &dir).await.unwrap();
    open(&pool, &dir).await.unwrap();
    let error = open(&pool, &other).await.err().unwrap();
    assert!(
        matches!(error, StoreError::OtherFolder { found: None, .. }),
        "an empty volume: {error}"
    );
    assert!(all_in(&other.0).is_empty(), "nothing was written to it");
    let error = FileStore::open(&pool, None, helper()).await.err().unwrap();
    assert!(matches!(error, StoreError::NoFolder(_)), "{error}");

    // The other way round: a new database and a folder in use.
    sqlx::query("TRUNCATE file_store")
        .execute(&pool)
        .await
        .unwrap();
    open(&pool, &dir).await.unwrap();
    sqlx::query("TRUNCATE file_store")
        .execute(&pool)
        .await
        .unwrap();
    std::fs::create_dir_all(dir.0.join("files/somewhere")).unwrap();
    let error = open(&pool, &dir).await.err().unwrap();
    assert!(matches!(error, StoreError::OtherDatabase { .. }), "{error}");
    std::fs::write(dir.0.join("loomis-files.id"), "nonsense").unwrap();
    let error = open(&pool, &dir).await.err().unwrap();
    assert!(matches!(error, StoreError::Disk(_)), "{error}");
}

/// An upload that has said how long it is, and sent `now` of it.
async fn begun(f: &Fixture, now: &[u8], length: usize) -> tokio::net::TcpStream {
    let query = [
        ("id", Uuid::now_v7().to_string()),
        ("name", "a.txt".into()),
        ("project", f.project.to_string()),
    ];
    let url = f.url("attachments", &query);
    let address = f.server.http.strip_prefix("http://").unwrap();
    let mut line = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = format!(
        "POST {}?{} HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {}\r\ncontent-length: {length}\r\n\r\n",
        url.path(),
        url.query().unwrap(),
        f.token
    );
    line.write_all(head.as_bytes()).await.unwrap();
    line.write_all(now).await.unwrap();
    line
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_person_sends_two_files_at_once_and_the_rest_wait(pool: PgPool) {
    use tokio::io::AsyncReadExt;

    let f = fixture(
        pool.clone(),
        FileStore::open(&pool, None, helper()).await.unwrap(),
    )
    .await;
    let slow = [begun(&f, b"a", 9).await, begun(&f, b"b", 9).await];
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut third = begun(&f, b"complete", 8).await;
    let mut answer = [0; 12];
    let early = tokio::time::timeout(Duration::from_secs(1), third.read_exact(&mut answer)).await;
    assert!(early.is_err(), "{}", String::from_utf8_lossy(&answer));
    drop(slow);
    let turn = tokio::time::timeout(Duration::from_secs(20), third.read_exact(&mut answer)).await;
    turn.unwrap().unwrap();
    assert_eq!(&answer, b"HTTP/1.1 201");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_in_the_database_is_read_piece_by_piece(pool: PgPool) {
    let f = fixture(
        pool.clone(),
        FileStore::open(&pool, None, helper()).await.unwrap(),
    )
    .await;
    let bytes: Vec<u8> = (0..700_000_u32).map(|n| (n % 251) as u8).collect();
    let id = f.upload("a.bin", &bytes).await;
    assert_eq!(f.file(id).await, bytes);
    for (from, to) in [
        (0, 0),
        (131_071, 131_073),
        (131_072, 262_143),
        (699_999, 700_000),
    ] {
        let part = format!("bytes={from}-{to}");
        let part = [(header::RANGE, part.as_str())];
        let answer = f.get_as(&f.token, id, "file", &[], &part).await;
        assert_eq!(answer.status(), 206);
        let end = bytes.len().min(to + 1);
        assert_eq!(
            answer.bytes().await.unwrap(),
            bytes[from..end],
            "{from}-{to}"
        );
    }
    let empty = f.upload("empty.txt", b"").await;
    assert_eq!(f.file(empty).await, b"");
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_a_folder_files_stay_in_the_database(pool: PgPool) {
    let f = fixture(
        pool.clone(),
        FileStore::open(&pool, None, helper()).await.unwrap(),
    )
    .await;
    let bytes = picture(300, 200);
    let id = f.upload("a.png", &bytes).await;
    assert_eq!(
        f.one::<i64>("SELECT count(*) FROM attachment_blobs").await,
        1
    );
    assert_eq!(f.one::<i64>("SELECT count(*) FROM file_contents").await, 0);
    assert_eq!(f.file(id).await, bytes);
    let part = [(header::RANGE, "bytes=1-3")];
    let answer = f.get_as(&f.token, id, "file", &[], &part).await;
    assert_eq!(answer.status(), 206);
    assert_eq!(&answer.bytes().await.unwrap()[..], b"PNG");
    let details = f.details(id).await;
    assert_eq!(
        (details.kind, details.copies, details.words),
        (FileKind::Picture, FileState::Never, FileState::Never)
    );
    let answer = f.copy(id, &[("size", "small")]).await;
    assert_eq!(answer.status(), 415);
    let settings = f.settings(&f.token).await;
    assert_eq!(settings.largest, domain::DATABASE_FILE_MAX_BYTES);
    assert!(!settings.copies);
}

#[sqlx::test(migrations = "../../migrations")]
async fn old_files_move_to_the_folder_and_only_whole_ones(pool: PgPool) {
    let f = fixture(pool.clone(), FileStore::database()).await;
    let text = f.upload("notes.txt", b"the old notes").await;
    let photo = f.upload("a.png", &picture(900, 600)).await;
    let same = f.upload("b.png", &picture(900, 600)).await;
    let damaged = f.upload("bad.txt", b"not as long as it was").await;
    f.exec("UPDATE attachments SET size = 5 WHERE filename = 'bad.txt'")
        .await;

    let dir = Dir::new();
    let store = open(&pool, &dir).await.unwrap();
    run_due_file_work(&pool, &store).await.unwrap();
    assert_eq!(dir.files().len(), 2, "each content once");
    let moved = "SELECT count(*) FROM attachments WHERE content IS NOT NULL";
    assert_eq!(f.one::<i64>(moved).await, 3);
    let kept = f.one::<i64>("SELECT count(*) FROM attachment_blobs").await;
    assert_eq!(kept, 4, "the database keeps its copies for now");
    // Again, as after a stop: nothing is left to do, and nothing is done twice.
    run_due_file_work(&pool, &store).await.unwrap();
    assert_eq!(f.one::<i64>(moved).await, 3);

    let f = Fixture {
        server: start_files(pool.clone(), None, store).await.0,
        ..f
    };
    assert_eq!(f.file(text).await, b"the old notes");
    assert_eq!(f.file(damaged).await, b"not as long as it was");
    let answer = f.copy(damaged, &[("size", "small")]).await;
    assert_eq!(answer.status(), 415, "it will never be ready");
    assert_eq!(f.settled(damaged).await.words, FileState::Failed);
    assert_eq!(f.settled(photo).await.copies, FileState::Ready);
    assert_eq!(f.settled(text).await.words, FileState::Ready);
    // One lost from the folder is still in the database.
    for file in dir.files() {
        std::fs::remove_file(file).unwrap();
    }
    assert_eq!(f.file(same).await, picture(900, 600));
}

#[sqlx::test(migrations = "../../migrations")]
async fn removed_files_are_erased_after_their_time_and_only_their_own(pool: PgPool) {
    let dir = Dir::new();
    let store = open(&pool, &dir).await.unwrap();
    let mut f = fixture(pool.clone(), store.clone()).await;
    let shared = f.upload("one.txt", b"in two places").await;
    let stays = f.upload("two.txt", b"in two places").await;
    let gone = f.upload("three.txt", b"in one place").await;
    let recent = f.upload("four.txt", b"removed today").await;
    for id in [shared, gone, recent] {
        f.owner
            .ack(Op::ArchiveAttachment { id, archived: true })
            .await;
    }
    let by = "SELECT count(*) FROM attachments WHERE archived_by IS NOT NULL";
    assert_eq!(f.one::<i64>(by).await, 3);
    f.exec(
        "UPDATE attachments SET archived_at = now() - interval '31 days' \
         WHERE filename IN ('one.txt', 'three.txt')",
    )
    .await;
    let before = f.one::<i64>("SELECT max(sync_id) FROM change_log").await;
    let night = async || {
        sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second' WHERE kind = 'nightly'")
            .execute(&pool)
            .await
            .unwrap();
        run_due_jobs(&pool).await.unwrap();
    };
    night().await;
    let all = f.one::<i64>("SELECT count(*) FROM attachments").await;
    assert_eq!(all, 4, "removed before the update: its time starts there");
    f.exec("UPDATE attachments SET kept_from = now() - interval '31 days'")
        .await;
    night().await;
    assert_eq!(f.one::<i64>("SELECT count(*) FROM attachments").await, 2);
    run_due_file_work(&pool, &store).await.unwrap();
    assert_eq!(dir.files().len(), 2);
    assert_eq!(f.file(stays).await, b"in two places");
    f.owner
        .ack(Op::ArchiveAttachment {
            id: recent,
            archived: false,
        })
        .await;
    assert_eq!(f.file(recent).await, b"removed today", "it can come back");
    assert_eq!(f.one::<i64>(by).await, 0);

    // The apps hear of it, so they do not offer it any more.
    let mut again = Client::connect(&f.server, f.workspace, &f.token).await;
    let missed = again.hello(before).await;
    let purged: Vec<AttachmentId> = missed
        .rows
        .iter()
        .chain(missed.changes.iter().map(|change| &change.row))
        .filter_map(|row| match row {
            Row::FilePurged(file) => Some(file.id),
            _ => None,
        })
        .collect();
    assert_eq!(purged.len(), 2);
    assert!(purged.contains(&shared) && purged.contains(&gone));
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_belongs_to_nobody_is_swept_away_in_time(pool: PgPool) {
    let dir = Dir::new();
    let store = open(&pool, &dir).await.unwrap();
    let f = fixture(pool.clone(), store.clone()).await;
    let id = f.upload("kept.txt", b"kept").await;
    let week = std::time::SystemTime::now() - Duration::from_hours(8 * 24);
    let leave = |path: PathBuf, old: bool| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        if old {
            file.set_modified(week).unwrap();
        }
        path
    };
    let ours = dir.0.join("files").join(f.workspace.to_string());
    let unknown = leave(ours.join("aa").join("aa".repeat(32)), true);
    let foreign = leave(ours.join("cc").join("readme.txt"), true);
    let stale = leave(dir.0.join("incoming").join("stale"), true);
    let arriving = leave(dir.0.join("incoming").join("arriving"), false);
    run_due_file_work(&pool, &store).await.unwrap();
    assert!(!stale.exists() && foreign.exists() && arriving.exists());
    assert!(
        unknown.exists(),
        "an older database may just have been restored"
    );
    let marks = || all_in(&dir.0.join("unknown"));
    let [mark] = &marks()[..] else {
        panic!("one mark, not {:?}", marks());
    };
    let file = std::fs::File::options().write(true).open(mark).unwrap();
    file.set_modified(week).unwrap();
    drop(file);
    run_due_file_work(&pool, &store).await.unwrap();
    assert!(!unknown.exists() && marks().is_empty());
    assert_eq!(f.file(id).await, b"kept");
    assert_eq!(f.one::<i64>("SELECT count(*) FROM file_contents").await, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_picture_has_copies_in_three_sizes(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let id = f.upload("plan.png", &picture(3000, 1500)).await;
    let details = f.settled(id).await;
    assert_eq!(
        (details.kind, details.copies, details.words),
        (FileKind::Picture, FileState::Ready, FileState::Never)
    );
    assert_eq!((details.width, details.height), (Some(3000), Some(1500)));
    let ready = all_in(&dir.0.join("copies"));
    assert_eq!(ready.len(), 2, "the two that nearly everyone needs");
    for (query, expected) in [
        (&[("size", "small")][..], (320, 160)),
        (&[("size", "screen")], (1280, 640)),
        (&[("size", "large")], (2560, 1280)),
        (&[("size", "small"), ("square", "true")], (320, 320)),
        // A picture has no pages, so all of these are one copy.
        (&[("size", "small"), ("page", "7")], (320, 160)),
    ] {
        let answer = f.copy(id, query).await;
        assert_eq!(answer.status(), 200, "{query:?}");
        assert_eq!(answer.headers()[header::CONTENT_TYPE], "image/webp");
        assert_eq!(answer.headers()[header::CACHE_CONTROL], "private, no-cache");
        assert_eq!(size_of(&answer.bytes().await.unwrap()), expected);
    }
    assert_eq!(all_in(&dir.0.join("copies")).len(), 4, "each made once");
    assert_eq!(f.copy(id, &[("size", "huge")]).await.status(), 400);
    let answer = f.copy(id, &[("size", "small")]).await;
    let tag = answer.headers()[header::ETAG].to_str().unwrap().to_owned();
    let small = [("size", "small".to_owned())];
    let known = [(header::IF_NONE_MATCH, tag.as_str())];
    let answer = f.get_as(&f.token, id, "copy", &small, &known).await;
    assert_eq!(answer.status(), 304);

    // Another quality makes other copies.
    let rules = FileRules {
        quality: Quality::Lossless,
        ..FileRules::default()
    };
    assert_eq!(f.put_rules(&f.token, &rules).await, 204);
    assert_eq!(all_in(&dir.0.join("copies")).len(), 0);
    let answer = f.get_as(&f.token, id, "copy", &small, &known).await;
    assert_eq!(answer.status(), 200);
    assert_eq!(&answer.bytes().await.unwrap()[12..16], b"VP8L");
}

fn pdf() -> Vec<u8> {
    let text = "BT /F1 12 Tf 20 350 Td (Offer for the bridge) Tj ET";
    let page = |contents| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 400] \
             /Resources << /Font << /F1 3 0 R >> >> /Contents {contents} 0 R >>"
        )
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Count 2 /Kids [4 0 R 5 0 R] >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        page(6),
        page(6),
        format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
    ];
    let mut file = b"%PDF-1.4\n".to_vec();
    let mut places = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        places.push(file.len());
        write!(file, "{} 0 obj\n{object}\nendobj\n", n + 1).unwrap();
    }
    let table = file.len();
    write!(file, "xref\n0 7\n0000000000 65535 f \n").unwrap();
    for place in places {
        writeln!(file, "{place:010} 00000 n ").unwrap();
    }
    write!(
        file,
        "trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF"
    )
    .unwrap();
    file
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_pdf_shows_its_pages_and_its_words_are_kept(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let id = f.upload("offer.pdf", &pdf()).await;
    let details = f.settled(id).await;
    assert_eq!(
        (details.kind, details.copies, details.words, details.pages),
        (FileKind::Pdf, FileState::Ready, FileState::Ready, Some(2))
    );
    assert!(
        all_in(&dir.0.join("copies")).is_empty(),
        "pages are drawn when looked at"
    );
    let words = f
        .one::<String>("SELECT string_agg(page || ':' || body, ' ' ORDER BY page) FROM file_texts")
        .await;
    assert_eq!(words, "1:Offer for the bridge 2:Offer for the bridge");
    for (query, expected) in [
        (&[("size", "small")][..], (160, 320)),
        (
            &[("size", "small"), ("page", "2"), ("square", "true")],
            (320, 320),
        ),
    ] {
        let answer = f.copy(id, query).await;
        assert_eq!(answer.status(), 200, "{query:?}");
        assert_eq!(size_of(&answer.bytes().await.unwrap()), expected);
    }
    for page in ["0", "3", "4000000000"] {
        let answer = f.copy(id, &[("size", "small"), ("page", page)]).await;
        assert_eq!(answer.status(), 404, "page {page}");
    }
    assert_eq!(all_in(&dir.0.join("copies")).len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn hostile_files_stop_nothing_and_programs_are_refused(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let mut huge = picture(20, 20);
    // The width and height in a PNG's first part.
    huge[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
    let cut = &picture(500, 500)[..2000];
    let broken = b"%PDF-1.7 and nothing that belongs in one";
    for (name, bytes) in [("huge.png", &huge[..]), ("cut.png", cut), ("x.pdf", broken)] {
        let id = f.upload(name, bytes).await;
        let details = f.settled(id).await;
        assert_eq!(details.copies, FileState::Failed, "{name}");
        let answer = f.copy(id, &[("size", "small")]).await;
        assert_eq!(answer.status(), 415, "{name}");
        assert_eq!(f.file(id).await, bytes, "{name} can still be fetched");
    }
    let word = f.upload("broken.docx", b"PK\x03\x04 broken").await;
    let details = f.settled(word).await;
    assert_eq!(
        (details.kind, details.words),
        (FileKind::Word, FileState::Failed)
    );
    let text = f
        .upload("a.svg", b"<svg><script>alert(1)</script></svg>")
        .await;
    assert_eq!(f.copy(text, &[("size", "small")]).await.status(), 415);

    for to in [
        ("issue", f.issue.to_string()),
        ("project", f.project.to_string()),
    ] {
        let (status, _) = f.upload_to(to.clone(), "setup.exe", b"anything").await;
        assert_eq!(status, 400, "by its name on {to:?}");
        let (status, _) = f
            .upload_to(to.clone(), "holiday.jpg", b"MZ\x90\0\x03")
            .await;
        assert_eq!(status, 400, "by its content on {to:?}");
    }
    assert_eq!(all_in(&dir.0.join("incoming")).len(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_workspace_settles_what_it_takes(pool: PgPool) {
    const MB: i64 = 1024 * 1024;
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let dana = member(&pool, f.workspace, "dana", "member").await;
    let dana = session(&pool, dana).await;
    let settings = f.settings(&dana).await;
    assert_eq!(settings.rules, FileRules::default());
    assert_eq!((settings.largest, settings.copies), (100 * MB, true));
    let rules = FileRules {
        max_bytes: Some(MB),
        kinds: Some(vec![FileKind::Text, FileKind::Other]),
        ..FileRules::default()
    };
    assert_eq!(f.put_rules(&dana, &rules).await, 403);
    let nonsense = FileRules {
        trash_days: 0,
        ..FileRules::default()
    };
    assert_eq!(f.put_rules(&f.token, &nonsense).await, 400);
    assert_eq!(f.put_rules(&f.token, &rules).await, 204);
    let settings = f.settings(&dana).await;
    assert_eq!((settings.rules, settings.largest), (rules.clone(), MB));
    let audited = "SELECT count(*) FROM audit_log WHERE what LIKE '%settings for files%'";
    assert_eq!(f.one::<i64>(audited).await, 1);

    let to = || ("project", f.project.to_string());
    let megabyte = vec![b'a'; 1024 * 1024];
    f.upload("fits.txt", &megabyte).await;
    let more = [&megabyte[..], b"a"].concat();
    assert_eq!(f.upload_to(to(), "more.txt", &more).await.0, 413);
    assert_eq!(f.upload_to(to(), "a.png", &picture(9, 9)).await.0, 415);
    let full = FileRules {
        space_bytes: Some(MB + 5),
        ..FileRules::default()
    };
    assert_eq!(f.put_rules(&f.token, &full).await, 204);
    assert_eq!(f.upload_to(to(), "six.txt", b"123456").await.0, 507);
    f.upload("five.txt", b"12345").await;
    // One person in one hour.
    f.exec("UPDATE attachments SET size = 104857600").await;
    assert_eq!(f.put_rules(&f.token, &FileRules::default()).await, 204);
    f.exec(
        "INSERT INTO attachments (id, workspace_id, project_id, filename, size, mime, uploader_id) \
         SELECT gen_random_uuid(), workspace_id, project_id, 'x', 104857600, 'x/y', uploader_id \
         FROM attachments CROSS JOIN generate_series(1, 25)",
    )
    .await;
    assert_eq!(f.upload_to(to(), "last.txt", b"1").await.0, 429);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_larger_than_the_limit_is_stopped_even_when_it_does_not_say_so(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let rules = FileRules {
        max_bytes: Some(1024 * 1024),
        ..FileRules::default()
    };
    assert_eq!(f.put_rules(&f.token, &rules).await, 204);
    let url = f.url(
        "attachments",
        &[
            ("id", Uuid::now_v7().to_string()),
            ("name", "long.bin".into()),
            ("project", f.project.to_string()),
        ],
    );
    let address = f.server.http.strip_prefix("http://").unwrap();
    let line = tokio::net::TcpStream::connect(address).await.unwrap();
    let (mut answer, mut line) = line.into_split();
    let head = format!(
        "POST {}?{} HTTP/1.1\r\nhost: x\r\nauthorization: Bearer {}\r\n\
         transfer-encoding: chunked\r\n\r\n",
        url.path(),
        url.query().unwrap(),
        f.token
    );
    line.write_all(head.as_bytes()).await.unwrap();
    let sending = tokio::spawn(async move {
        let chunk = [&b"10000\r\n"[..], &vec![7; 65_536], b"\r\n"].concat();
        for _ in 0..100 {
            if line.write_all(&chunk).await.is_err() {
                break;
            }
        }
        line
    });
    let mut status = [0; 12];
    answer.read_exact(&mut status).await.unwrap();
    assert_eq!(&status, b"HTTP/1.1 413");
    drop(sending.await.unwrap());
    assert!(dir.files().is_empty() && all_in(&dir.0.join("incoming")).is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refused_upload_leaves_nothing_on_the_disk(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let id = f.upload("one.txt", b"the first").await;
    // Reading its words uses the same folder for a moment.
    f.settled(id).await;
    let query = [
        ("id", id.to_string()),
        ("name", "two.txt".to_owned()),
        ("project", f.project.to_string()),
    ];
    let answer = reqwest::Client::new()
        .post(f.url("attachments", &query))
        .bearer_auth(&f.token)
        .body("another under the same id")
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 409);
    assert_eq!(dir.files().len(), 1);
    assert_eq!(all_in(&dir.0.join("incoming")).len(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_that_is_lost_does_not_hold_up_the_others(pool: PgPool) {
    let dir = Dir::new();
    let f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    f.exec(
        "INSERT INTO file_contents (workspace_id, sha256, size, kind, picture, words, created_at) \
         SELECT id, sha256('lost'), 4, 'text', 'none', 'waiting', now() + interval '1 day' \
         FROM workspaces",
    )
    .await;
    f.exec(
        "INSERT INTO attachments (id, workspace_id, project_id, filename, size, mime, \
             uploader_id, content) \
         SELECT gen_random_uuid(), workspace_id, id, 'lost.txt', 4, 'text/plain', \
             (SELECT user_id FROM memberships LIMIT 1), sha256('lost') \
         FROM projects",
    )
    .await;
    let first = f.upload("one.txt", b"wakes the worker").await;
    let second = f.upload("two.txt", b"comes after the lost one").await;
    // At worst at the worker's next look, a minute later.
    for id in [first, second] {
        assert_eq!(f.settled(id).await.words, FileState::Ready);
    }
    let lost = "SELECT words FROM file_contents WHERE sha256 = sha256('lost')";
    assert_eq!(
        f.one::<String>(lost).await,
        "waiting",
        "the file is not at fault"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_open_app_hears_that_a_file_was_erased(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let id = f.upload("one.txt", b"goes for good").await;
    f.owner
        .ack(Op::ArchiveAttachment { id, archived: true })
        .await;
    f.exec(
        "UPDATE attachments SET archived_at = now() - interval '31 days', \
             kept_from = now() - interval '31 days'",
    )
    .await;
    sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second' WHERE kind = 'nightly'")
        .execute(&pool)
        .await
        .unwrap();
    // The server's own worker looks every half minute.
    let until = Instant::now() + Duration::from_secs(90);
    while f.one::<i64>("SELECT count(*) FROM attachments").await > 0 {
        assert!(Instant::now() < until);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let erased =
        |change: &protocol::Change| matches!(&change.row, Row::FilePurged(file) if file.id == id);
    f.owner.changes_until(erased).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_what_stops_the_helper_counts_against_a_file(pool: PgPool) {
    let f = fixture(pool.clone(), FileStore::database()).await;
    f.upload("offer.pdf", &pdf()).await;
    let dir = Dir::new();
    let store = open(&pool, &dir).await.unwrap();
    run_due_file_work(&pool, &store).await.unwrap();
    let state = "SELECT picture || ' ' || words FROM file_contents";
    let again = "UPDATE file_contents SET picture = 'waiting', words = 'waiting', tries = 0";
    assert_eq!(f.one::<String>(state).await, "ready ready");

    // The disk does not give it, a few times.
    f.exec(again).await;
    let place = dir.files().remove(0);
    let away = dir.0.join("away");
    std::fs::rename(&place, &away).unwrap();
    for _ in 0..4 {
        run_due_file_work(&pool, &store).await.unwrap();
        assert_eq!(f.one::<String>(state).await, "waiting waiting");
    }
    std::fs::rename(&away, &place).unwrap();
    run_due_file_work(&pool, &store).await.unwrap();
    assert_eq!(f.one::<String>(state).await, "ready ready");

    // It stops the helper every time.
    f.exec(again).await;
    let crashing = if cfg!(windows) {
        "C:/Windows/System32/where.exe"
    } else {
        "/bin/false"
    };
    let bad = FileStore::open(&pool, Some(dir.0.clone()), crashing.into())
        .await
        .unwrap();
    run_due_file_work(&pool, &bad).await.unwrap();
    assert_eq!(f.one::<String>(state).await, "failed failed");
    let before = f.one::<i16>("SELECT tries FROM file_contents").await;
    assert_eq!(before, 2, "given up at the third");
    // The third one leaves the words out, so the pages can still be seen.
    f.exec(again).await;
    f.exec("UPDATE file_contents SET tries = 2").await;
    run_due_file_work(&pool, &store).await.unwrap();
    assert_eq!(f.one::<String>(state).await, "ready failed");

    // The server went down over it, time after time.
    f.exec(again).await;
    f.exec("UPDATE file_contents SET unanswered = 5").await;
    run_due_file_work(&pool, &store).await.unwrap();
    assert_eq!(f.one::<String>(state).await, "failed failed");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_that_could_not_be_moved_is_tried_again(pool: PgPool) {
    let f = fixture(pool.clone(), FileStore::database()).await;
    f.upload("old.txt", b"from the database").await;
    let dir = Dir::new();
    let store = open(&pool, &dir).await.unwrap();
    // Something stands where the workspace's folder belongs.
    let ours = dir.0.join("files").join(f.workspace.to_string());
    std::fs::create_dir_all(dir.0.join("files")).unwrap();
    std::fs::write(&ours, "in the way").unwrap();
    let f = Fixture {
        server: start_files(pool.clone(), None, store).await.0,
        ..f
    };
    tokio::time::sleep(Duration::from_secs(3)).await;
    let moved = "SELECT count(*) FROM attachments WHERE content IS NOT NULL";
    assert_eq!(f.one::<i64>(moved).await, 0);
    std::fs::remove_file(&ours).unwrap();
    // This wakes the worker.
    f.upload("new.txt", b"straight to the folder").await;
    let until = Instant::now() + Duration::from_secs(20);
    while f.one::<i64>(moved).await < 2 {
        assert!(Instant::now() < until, "given up until the next start");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn trouble_in_one_workspace_leaves_the_others_tidy(pool: PgPool) {
    let dir = Dir::new();
    let store = open(&pool, &dir).await.unwrap();
    let (one, _) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let (two, _) = bootstrap(&pool, "eve@example.com", "other", "Other")
        .await
        .unwrap();
    let files = dir.0.join("files");
    let unknown = files.join(two.to_string()).join("aa");
    std::fs::create_dir_all(&unknown).unwrap();
    std::fs::write(unknown.join("aa".repeat(32)), "nobody's").unwrap();
    std::fs::write(files.join(one.to_string()), "in the way").unwrap();
    std::fs::create_dir_all(dir.0.join("incoming")).unwrap();
    let stale = dir.0.join("incoming").join("stale");
    let file = std::fs::File::create(&stale).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_hours(48))
        .unwrap();
    drop(file);
    run_due_file_work(&pool, &store).await.ok();
    assert_eq!(all_in(&dir.0.join("unknown")).len(), 1, "the other one");
    assert!(!stale.exists());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_database_that_is_busy_does_not_count_against_a_file(pool: PgPool) {
    let f = fixture(pool.clone(), FileStore::database()).await;
    f.upload("offer.pdf", &pdf()).await;
    let dir = Dir::new();
    let store = open(&pool, &dir).await.unwrap();
    for (code, counted) in [("55P03", 0), ("22021", 1)] {
        f.exec(&format!(
            "CREATE OR REPLACE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'no' USING ERRCODE = '{code}'; END $$"
        ))
        .await;
        f.exec(
            "CREATE OR REPLACE TRIGGER refuse BEFORE INSERT ON file_texts \
             FOR EACH ROW EXECUTE FUNCTION refuse()",
        )
        .await;
        run_due_file_work(&pool, &store).await.unwrap();
        let tries = "SELECT tries FROM file_contents WHERE unanswered = 0";
        assert_eq!(f.one::<i16>(tries).await, counted, "{code}");
    }
}

impl Fixture {
    async fn look_for(&self, token: &str, asked: &FileSearch) -> Result<FileHits, u16> {
        let url = self.url(&format!("workspaces/{}/file-search", self.workspace), &[]);
        let request = reqwest::Client::new().post(url).bearer_auth(token);
        let answer = request.json(asked).send().await.unwrap();
        match answer.status().as_u16() {
            200 => Ok(answer.json().await.unwrap()),
            refused => Err(refused),
        }
    }

    /// The names of the files that `text` finds for the owner, sorted.
    async fn names(&self, text: &str) -> Vec<String> {
        let found = self.look_for(&self.token, &asked(text)).await.unwrap();
        let mut names: Vec<_> = found.hits.into_iter().map(|hit| hit.file.name).collect();
        names.sort();
        names
    }
}

fn asked(text: &str) -> FileSearch {
    FileSearch {
        text: text.into(),
        project: None,
        file: None,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn files_are_found_by_the_words_in_them(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let terms = b"First words.\nThe payment terms are <b>30 days</b> from the invoice.";
    let to = ("issue", f.issue.to_string());
    let (_, contract) = f.upload_to(to, "contract.txt", terms).await;
    f.settled(contract).await;
    let late = f
        .upload("late.md", b"Terms of payment, late: two invoices")
        .await;
    f.settled(late).await;
    let offer = f.upload("offer.pdf", &pdf()).await;
    f.settled(offer).await;

    for (text, expected) in [
        ("payment terms", &["contract.txt", "late.md"][..]),
        ("paym", &["contract.txt", "late.md"]),
        ("\"payment terms\"", &["contract.txt"]),
        ("payment -late", &["contract.txt"]),
        ("invoice ", &["contract.txt", "late.md"]),
        ("invoices ", &["contract.txt", "late.md"]),
        ("the", &["contract.txt", "offer.pdf"]),
        ("bridge", &["offer.pdf"]),
        ("payment bridge", &[]),
        ("p", &[]),
        ("' | !x & (", &[]),
    ] {
        assert_eq!(f.names(text).await, expected, "{text}");
    }

    let found = f.look_for(&f.token, &asked("payment ter")).await.unwrap();
    let best = found
        .hits
        .iter()
        .find(|hit| hit.file.id == contract)
        .unwrap();
    assert_eq!(
        (best.file.project, best.file.issue, best.page),
        (Some(f.project), Some(f.issue), 1)
    );
    let line: String = best.line.iter().map(|piece| piece.text.as_str()).collect();
    assert!(line.contains("The payment terms are"), "{line:?}");
    let marked: Vec<_> = best.line.iter().filter(|piece| piece.found).collect();
    assert_eq!(marked[0].text, "payment terms", "{:?}", best.line);
    assert_eq!((found.more, found.unread), (false, 0));

    let pages = FileSearch {
        file: Some(offer),
        ..asked("bridge")
    };
    let pages = f.look_for(&f.token, &pages).await.unwrap().hits;
    assert_eq!(pages.iter().map(|hit| hit.page).collect::<Vec<_>>(), [1, 2]);

    let gone = |id| Op::ArchiveAttachment { id, archived: true };
    f.owner.ack(gone(contract)).await;
    assert_eq!(f.names("payment").await, ["late.md"], "a removed file");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_search_says_nothing_of_files_one_may_not_open(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let to = ("issue", f.issue.to_string());
    let words = b"The merger is planned for spring";
    let (_, secret) = f.upload_to(to, "secret.txt", words).await;
    f.settled(secret).await;
    let dana = member(&pool, f.workspace, "dana", "member").await;
    let dana = session(&pool, dana).await;
    let eve = bootstrap(&pool, "eve@example.com", "other", "Other")
        .await
        .unwrap()
        .1;
    let eve = session(&pool, eve).await;
    let nothing = FileHits::default();
    for hidden in [
        asked("merger"),
        FileSearch {
            project: Some(f.project),
            ..asked("merger")
        },
        FileSearch {
            file: Some(secret),
            ..asked("merger")
        },
    ] {
        assert_eq!(
            f.look_for(&dana, &hidden).await,
            Ok(nothing.clone()),
            "{hidden:?}"
        );
        assert_eq!(f.look_for(&eve, &hidden).await, Err(403));
        assert_eq!(f.look_for("nobody", &hidden).await, Err(401));
        assert_eq!(f.look_for(&f.token, &hidden).await.unwrap().hits.len(), 1);
    }

    let channel = ChannelId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateChannel {
            id: channel,
            kind: ChannelKind::Private,
            name: "board".into(),
            topic: String::new(),
            members: Vec::new(),
            voice: false,
        })
        .await;
    let to = ("channel", channel.to_string());
    let (_, sent) = f
        .upload_to(to, "minutes.txt", b"We buy the lighthouse")
        .await;
    f.settled(sent).await;
    assert_eq!(
        f.names("lighthouse").await,
        Vec::<String>::new(),
        "not sent yet"
    );
    f.owner
        .ack(Op::PostMessage {
            id: MessageId::from_uuid(Uuid::now_v7()),
            channel,
            thread: None,
            text: "Minutes".into(),
            mentions: Vec::new(),
            files: vec![sent],
            card: None,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        })
        .await;
    let found = f.look_for(&f.token, &asked("lighthouse")).await.unwrap();
    assert_eq!(found.hits[0].file.channel, Some(channel));
    assert_eq!(
        f.look_for(&dana, &asked("lighthouse")).await,
        Ok(nothing.clone())
    );
    let here = FileSearch {
        project: Some(f.project),
        ..asked("lighthouse")
    };
    assert_eq!(f.look_for(&f.token, &here).await, Ok(nothing.clone()));

    f.exec("UPDATE file_contents SET words = 'waiting'").await;
    assert_eq!(
        f.look_for(&dana, &asked("merger")).await,
        Ok(nothing),
        "nor that one waits"
    );
    assert_eq!(
        f.look_for(&f.token, &asked("spring")).await.unwrap().unread,
        2,
        "the task's and the channel's"
    );

    f.owner
        .ack(Op::UpdateIssue {
            id: f.issue,
            patch: protocol::IssuePatch {
                archived: Some(true),
                ..Default::default()
            },
        })
        .await;
    assert_eq!(
        f.names("merger").await,
        Vec::<String>::new(),
        "a task in the trash"
    );
}

impl Fixture {
    async fn kept<T: serde::de::DeserializeOwned>(
        &self,
        method: reqwest::Method,
        name: &str,
        token: &str,
        body: Option<&FileListing>,
    ) -> Result<T, u16> {
        let url = self.url(&format!("workspaces/{}/{name}", self.workspace), &[]);
        let mut request = reqwest::Client::new()
            .request(method, url)
            .bearer_auth(token);
        if let Some(body) = body {
            request = request.json(body);
        }
        let answer = request.send().await.unwrap();
        match answer.status().as_u16() {
            200 => Ok(answer.json().await.unwrap()),
            refused => Err(refused),
        }
    }

    async fn totals(&self, token: &str) -> Result<FileTotals, u16> {
        self.kept(reqwest::Method::GET, "file-totals", token, None)
            .await
    }

    async fn listed(&self, token: &str, asked: &FileListing) -> Result<Vec<String>, u16> {
        let list: ListedFiles = self
            .kept(reqwest::Method::POST, "file-list", token, Some(asked))
            .await?;
        Ok(list.files.into_iter().map(|file| file.name).collect())
    }

    /// A page of `limit` files after `skip`: how many it has, whether more follow, and of how many.
    async fn page(&self, skip: u32, limit: u16) -> (usize, bool, Option<u32>) {
        let asked = FileListing {
            skip,
            limit: Some(limit),
            ..FileListing::default()
        };
        let list: Result<ListedFiles, u16> = self
            .kept(
                reqwest::Method::POST,
                "file-list",
                &self.token,
                Some(&asked),
            )
            .await;
        let list = list.unwrap();
        (list.files.len(), list.more, list.total)
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_looks_after_the_files_without_seeing_private_ones(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let ada = f.token.clone();
    let share = |files, bytes| FileShare { files, bytes };
    let big = f.upload("big.txt", &[b'a'; 3000]).await;
    let twin = f.upload("twin.txt", &[b'a'; 3000]).await;
    let small = f.upload("small.pdf", &pdf()).await;
    for id in [big, twin, small] {
        f.settled(id).await;
    }
    let pdf_size = pdf().len() as u64;
    let archive = |id| Op::ArchiveAttachment { id, archived: true };
    f.owner.ack(archive(twin)).await;

    let all = f.totals(&ada).await.unwrap();
    assert_eq!(all.space, 3000 + pdf_size, "the same content counts once");
    assert_eq!(all.files, share(2, 3000 + pdf_size));
    assert_eq!((all.trash, all.hidden), (share(1, 3000), share(0, 0)));
    let kinds = [
        (FileKind::Text, share(2, 6000)),
        (FileKind::Pdf, share(1, pdf_size)),
    ];
    assert_eq!(all.kinds, kinds);
    let sum = share(3, 6000 + pdf_size);
    assert_eq!(all.projects, [(f.project, sum)]);
    assert_eq!((all.people.len(), all.people[0].1), (1, sum));
    assert_eq!(all.months.len(), 1);
    assert_eq!(all.months[0].1, 6000 + pdf_size);
    assert_eq!((all.waiting, all.failed, all.unmoved), (0, 0, 0));

    let by = |list| FileListing {
        list,
        ..FileListing::default()
    };
    let listed = [
        (by(FileSort::Newest), &["small.pdf", "big.txt"][..]),
        (by(FileSort::Largest), &["big.txt", "small.pdf"]),
        (by(FileSort::Trash), &["twin.txt"]),
        (by(FileSort::Unsent), &[]),
        (by(FileSort::Failed), &[]),
        (
            FileListing {
                text: "BIG".into(),
                ..by(FileSort::Newest)
            },
            &["big.txt"],
        ),
        (
            FileListing {
                kind: Some(FileKind::Pdf),
                days: Some(1),
                project: Some(f.project),
                ..by(FileSort::Newest)
            },
            &["small.pdf"],
        ),
        (
            FileListing {
                skip: 1,
                ..by(FileSort::Newest)
            },
            &["big.txt"],
        ),
    ];
    for (asked, names) in listed {
        assert_eq!(f.listed(&ada, &asked).await.unwrap(), names, "{asked:?}");
    }
    assert_eq!(f.page(0, 1).await, (1, true, Some(2)));
    assert_eq!(f.page(1, 1).await, (1, false, Some(2)));
    assert_eq!(f.page(9, 1).await, (0, false, Some(2)), "past the end");
    assert_eq!(f.page(0, 0).await, (1, true, Some(2)));

    // An admin who is not in the private channel.
    let channel = ChannelId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateChannel {
            id: channel,
            kind: ChannelKind::Private,
            name: "board".into(),
            topic: String::new(),
            members: Vec::new(),
            voice: false,
        })
        .await;
    let to = ("channel", channel.to_string());
    let words = b"We buy the lighthouse";
    let (_, sent) = f.upload_to(to, "minutes.txt", words).await;
    f.settled(sent).await;
    assert_eq!(
        f.listed(&ada, &by(FileSort::Unsent)).await.unwrap(),
        ["minutes.txt"]
    );
    let dana = member(&pool, f.workspace, "dana", "admin").await;
    let dana = session(&pool, dana).await;
    let seen = f.totals(&dana).await.unwrap();
    assert_eq!(seen.files, share(3, 3021 + pdf_size), "counted");
    assert_eq!(seen.hidden, share(1, 21));
    assert_eq!(seen.projects, all.projects, "an admin sees every project");
    for (list, names) in [
        (FileSort::Newest, &["small.pdf", "big.txt"][..]),
        (FileSort::Unsent, &[]),
    ] {
        assert_eq!(f.listed(&dana, &by(list)).await.unwrap(), names);
    }
    let empty = |token| f.kept::<u32>(reqwest::Method::DELETE, "file-trash", token, None);
    assert_eq!(empty(&dana).await, Ok(1), "the project's");

    let eli = member(&pool, f.workspace, "eli", "member").await;
    let eli = session(&pool, eli).await;
    assert_eq!(f.totals(&eli).await, Err(403));
    assert_eq!(f.listed(&eli, &by(FileSort::Newest)).await, Err(403));
    assert_eq!(empty(&eli).await, Err(403));

    assert_eq!(empty(&ada).await, Ok(0));
    assert_eq!(f.totals(&ada).await.unwrap().trash, share(0, 0));
    let gone =
        |change: &protocol::Change| matches!(&change.row, Row::FilePurged(row) if row.id == twin);
    f.owner.changes_until(gone).await;
}

fn folder_id() -> FolderId {
    FolderId::from_uuid(Uuid::now_v7())
}

/// The project's folders and documents as one who opens the app now gets them.
async fn shelf(f: &Fixture, token: &str) -> (Vec<FolderRow>, Vec<AttachmentRow>) {
    let mut fresh = Client::connect(&f.server, f.workspace, token).await;
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    for row in fresh.hello(0).await.rows {
        match row {
            Row::Folder(folder) => folders.push(folder),
            Row::Attachment(file) => files.push(file),
            _ => {}
        }
    }
    folders.sort_by_key(|folder| folder.id);
    (folders, files)
}

#[sqlx::test(migrations = "../../migrations")]
async fn documents_are_kept_in_folders(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let (project, [design, screens, twin]) = (f.project, [(); 3].map(|()| folder_id()));
    let create = |id, parent, name: &str| Op::CreateFolder {
        id,
        project,
        parent,
        name: name.to_owned(),
    };
    f.owner.ack(create(design, None, " Design ")).await;
    f.owner.ack(create(screens, Some(design), "Screens")).await;
    f.owner.ack(create(twin, None, "design")).await;
    let code = f.owner.reject(create(folder_id(), None, "a/b")).await;
    assert_eq!(code, RejectCode::Invalid);

    let to = ("folder", screens.to_string());
    let (status, inside) = f.upload_to(to, "home.txt", b"in a folder").await;
    assert_eq!(status, 201);
    let top = f.upload("top.txt", b"at the top").await;
    let move_to = |id, folder| Op::MoveAttachment { id, folder };
    f.owner.ack(move_to(top, Some(design))).await;

    let (folders, files) = shelf(&f, &f.token).await;
    let names: Vec<_> = folders
        .iter()
        .map(|f| (f.name.as_str(), f.parent))
        .collect();
    assert_eq!(
        names,
        [
            ("Design", None),
            ("Screens", Some(design)),
            ("design (2)", None)
        ]
    );
    let place = |id| files.iter().find(|file| file.id == id).unwrap().folder;
    assert_eq!((place(inside), place(top)), (Some(screens), Some(design)));

    // A task's file lies in no folder, and nothing goes to a folder that is not there.
    let to = ("issue", f.issue.to_string());
    let (_, on_task) = f.upload_to(to, "note.txt", b"on a task").await;
    let code = f.owner.reject(move_to(on_task, Some(design))).await;
    assert_eq!(code, RejectCode::Invalid);
    let code = f.owner.reject(move_to(top, Some(folder_id()))).await;
    assert_eq!(code, RejectCode::Conflict);
    let to = ("folder", folder_id().to_string());
    assert_eq!(f.upload_to(to, "lost.txt", b"nowhere").await.0, 404);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_folder_goes_to_the_trash_with_what_is_in_it_and_comes_back(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let (project, [design, screens]) = (f.project, [(); 2].map(|()| folder_id()));
    for (id, parent, name) in [(design, None, "Design"), (screens, Some(design), "Screens")] {
        let name = name.to_owned();
        f.owner
            .ack(Op::CreateFolder {
                id,
                project,
                parent,
                name,
            })
            .await;
    }
    let to = ("folder", screens.to_string());
    let (_, file) = f.upload_to(to.clone(), "home.txt", b"in a folder").await;
    let changes = "SELECT count(*) FROM change_log";
    let before = f.one::<i64>(changes).await;
    let trash = |id, archived| Op::ArchiveFolder { id, archived };
    f.owner.ack(trash(design, true)).await;
    assert_eq!(f.one::<i64>(changes).await, before + 1, "one row for all");

    // Nothing is changed in the trash, and what was on its way is not lost there.
    for op in [
        Op::RenameFolder {
            id: screens,
            name: "Views".to_owned(),
        },
        Op::MoveFolder {
            id: design,
            parent: None,
        },
        Op::MoveAttachment {
            id: file,
            folder: Some(screens),
        },
    ] {
        assert_eq!(f.owner.reject(op).await, RejectCode::Conflict);
    }
    let (status, late) = f.upload_to(to, "late.txt", b"on its way").await;
    assert_eq!(status, 201);
    let (_, files) = shelf(&f, &f.token).await;
    assert_eq!(files.iter().find(|f| f.id == late).unwrap().folder, None);

    // Removed on its own first, a folder comes back to the top while its place is in the trash.
    f.owner.ack(trash(screens, true)).await;
    f.owner.ack(trash(screens, false)).await;
    let parents = |folders: &[FolderRow]| folders.iter().map(|f| f.parent).collect::<Vec<_>>();
    assert_eq!(parents(&shelf(&f, &f.token).await.0), [None, None]);
    f.owner.ack(trash(design, false)).await;
    let back = Op::MoveFolder {
        id: screens,
        parent: Some(design),
    };
    f.owner.ack(back).await;
    let (folders, files) = shelf(&f, &f.token).await;
    assert_eq!(parents(&folders), [None, Some(design)]);
    assert!(folders.iter().all(|folder| !folder.archived));
    let home = files.iter().find(|f| f.id == file).unwrap();
    assert_eq!((home.folder, home.archived), (Some(screens), false));

    // For good: at once, or when its time is over.
    let erase = Op::EraseFolder { id: design };
    assert_eq!(f.owner.reject(erase.clone()).await, RejectCode::Invalid);
    f.owner.ack(trash(design, true)).await;
    f.owner.ack(erase).await;
    let (folders, files) = shelf(&f, &f.token).await;
    assert_eq!(folders, []);
    assert_eq!(files.iter().map(|f| f.id).collect::<Vec<_>>(), [late]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_lies_in_a_removed_folder_is_in_the_trash_everywhere(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let ada = f.token.clone();
    let (project, [plans, inner]) = (f.project, [(); 2].map(|()| folder_id()));
    for (id, parent, name) in [(plans, None, "Plans"), (inner, Some(plans), "Inner")] {
        let name = name.to_owned();
        let op = Op::CreateFolder {
            id,
            project,
            parent,
            name,
        };
        f.owner.ack(op).await;
    }
    let to = ("folder", inner.to_string());
    let (_, first) = f
        .upload_to(to.clone(), "a.txt", b"The lighthouse plan")
        .await;
    let (_, second) = f.upload_to(to, "b.txt", b"The lighthouse budget").await;
    for id in [first, second] {
        f.settled(id).await;
    }
    assert_eq!(f.names("lighthouse").await, ["a.txt", "b.txt"]);
    let by = |list| FileListing {
        list,
        ..FileListing::default()
    };
    let trash = |archived| Op::ArchiveFolder {
        id: plans,
        archived,
    };
    f.owner.ack(trash(true)).await;
    assert_eq!(f.names("lighthouse").await, Vec::<String>::new());
    let totals = f.totals(&ada).await.unwrap();
    assert_eq!((totals.files.files, totals.trash.files), (0, 2));
    assert_eq!(
        f.listed(&ada, &by(FileSort::Newest)).await.unwrap(),
        [""; 0]
    );
    let there = f.listed(&ada, &by(FileSort::Trash)).await.unwrap();
    assert_eq!(there, ["b.txt", "a.txt"]);

    // One of them comes back alone, to the top, and the other goes for good alone.
    let back = Op::ArchiveAttachment {
        id: first,
        archived: false,
    };
    f.owner.ack(back).await;
    assert_eq!(f.names("lighthouse").await, ["a.txt"]);
    let (_, files) = shelf(&f, &ada).await;
    assert_eq!(files.iter().find(|f| f.id == first).unwrap().folder, None);
    let erase = |id| Op::EraseAttachment { id };
    assert_eq!(f.owner.reject(erase(first)).await, RejectCode::Invalid);
    f.owner.ack(erase(second)).await;
    f.owner.ack(trash(false)).await;
    assert_eq!(f.names("lighthouse").await, ["a.txt"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_removed_folder_is_erased_after_its_time(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let (project, [old, new]) = (f.project, [(); 2].map(|()| folder_id()));
    for (id, name) in [(old, "Old"), (new, "New")] {
        let (parent, name) = (None, name.to_owned());
        f.owner
            .ack(Op::CreateFolder {
                id,
                project,
                parent,
                name,
            })
            .await;
        let to = ("folder", id.to_string());
        assert_eq!(f.upload_to(to, "home.txt", b"in a folder").await.0, 201);
        f.owner.ack(Op::ArchiveFolder { id, archived: true }).await;
    }
    f.exec("UPDATE folders SET archived_at = now() - interval '31 days' WHERE name = 'Old'")
        .await;
    // More than goes at once.
    f.exec(
        "INSERT INTO attachments (id, workspace_id, project_id, folder_id, filename, size, mime, \
             uploader_id, content) \
         SELECT gen_random_uuid(), a.workspace_id, a.project_id, a.folder_id, n || '.txt', a.size, \
             a.mime, a.uploader_id, a.content \
         FROM attachments a JOIN folders f ON f.id = a.folder_id AND f.name = 'Old', \
             generate_series(1, 1100) n",
    )
    .await;
    sqlx::query("UPDATE jobs SET run_at = now() - interval '1 second' WHERE kind = 'nightly'")
        .execute(&pool)
        .await
        .unwrap();
    run_due_jobs(&pool).await.unwrap();
    let (folders, files) = shelf(&f, &f.token).await;
    assert_eq!(folders.iter().map(|f| f.id).collect::<Vec<_>>(), [new]);
    assert_eq!(
        files.iter().map(|f| f.folder).collect::<Vec<_>>(),
        [Some(new)]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_people_who_move_folders_at_once_never_make_a_loop(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let (project, [a, b]) = (f.project, [(); 2].map(|()| folder_id()));
    for (id, name) in [(a, "A"), (b, "B")] {
        let (parent, name) = (None, name.to_owned());
        f.owner
            .ack(Op::CreateFolder {
                id,
                project,
                parent,
                name,
            })
            .await;
    }
    let mut other = Client::connect(&f.server, f.workspace, &f.token).await;
    other.hello(0).await;
    let into = |id, parent| Op::MoveFolder {
        id,
        parent: Some(parent),
    };
    let answers = tokio::join!(f.owner.mutate(into(a, b)), other.mutate(into(b, a)));
    let taken = [answers.0, answers.1]
        .iter()
        .filter(|answer| matches!(answer, protocol::ServerMessage::Ack { .. }))
        .count();
    assert_eq!(taken, 1, "whoever came second is refused");
    let (folders, _) = shelf(&f, &f.token).await;
    assert_eq!(folders.iter().filter(|f| f.parent.is_none()).count(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_may_only_look_changes_no_folder(pool: PgPool) {
    let dir = Dir::new();
    let mut f = fixture(pool.clone(), open(&pool, &dir).await.unwrap()).await;
    let (project, id) = (f.project, folder_id());
    let create = |id| Op::CreateFolder {
        id,
        project,
        parent: None,
        name: "Design".to_owned(),
    };
    f.owner.ack(create(id)).await;
    let guest = member(&pool, f.workspace, "guest", "guest").await;
    let token = session(&pool, guest).await;
    let mut eyes = Client::connect(&f.server, f.workspace, &token).await;
    eyes.hello(0).await;
    assert_eq!(shelf(&f, &token).await.0, [], "not in the project");
    let code = eyes.reject(create(folder_id())).await;
    assert_eq!(code, RejectCode::NotFound);

    f.owner
        .ack(Op::SetProjectRole {
            project,
            user: guest,
            role: Some(ProjectRole::Viewer),
        })
        .await;
    assert_eq!(shelf(&f, &token).await.0.len(), 1);
    for op in [
        create(folder_id()),
        Op::RenameFolder {
            id,
            name: "Mine".to_owned(),
        },
        Op::ArchiveFolder { id, archived: true },
        Op::EraseFolder { id },
    ] {
        assert_eq!(eyes.reject(op).await, RejectCode::Forbidden);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_server_keeps_room_whatever_a_workspace_allows_itself(pool: PgPool) {
    let small = |workspace, database| {
        FileStore::database().with_limits(server::SpaceLimits {
            workspace,
            database,
        })
    };
    let f = fixture(pool.clone(), small(Some(1_000), None)).await;
    let to = || ("project", f.project.to_string());
    let bytes = [b'a'; 700];
    f.upload("one.txt", &bytes).await;
    assert_eq!(f.upload_to(to(), "two.txt", &bytes).await.0, 507);
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_uploads_at_once_do_not_pass_the_limit(pool: PgPool) {
    let limits = server::SpaceLimits {
        workspace: Some(1_000),
        database: None,
    };
    let f = fixture(pool, FileStore::database().with_limits(limits)).await;
    let to = || ("project", f.project.to_string());
    let bytes = [b'a'; 700];
    let (one, two) = tokio::join!(
        f.upload_to(to(), "one.txt", &bytes),
        f.upload_to(to(), "two.txt", &bytes)
    );
    let mut answers = [one.0, two.0];
    answers.sort_unstable();
    assert_eq!(answers, [201, 507]);
}
