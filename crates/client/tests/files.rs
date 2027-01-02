//! Files between an app and the server: sent piece by piece, looked at again without a
//! connection, saved, and gone when they are erased.
#![allow(clippy::unwrap_used, clippy::panic, reason = "tests")]
mod common;

use std::{path::PathBuf, sync::Arc};

use client::{Connection, Engine, FileError, FilePart, FileSource, NewFile, UploadError};
use common::{Proxy, TempCache, WAIT, engine, member, session, start, wait_for};
use domain::{
    AttachmentId, CopySize, FileKind, IssueId, IssueType, Priority, ProjectId, SortKey, Visibility,
};
use protocol::{AttachTo, FileCopy, IssuePatch, Op};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

/// A folder of this test's own: the cache lies in it, so what is kept beside it is seen by no
/// other test.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("loomis-files-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn cache(&self) -> TempCache {
        TempCache(self.0.join("cache.sqlite"))
    }

    fn kept(&self) -> usize {
        let dir = std::fs::read_dir(self.0.join("cache.seen"));
        dir.map_or(0, |dir| {
            dir.flatten().filter(|e| e.path().is_file()).count()
        })
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn new_file(name: &str, bytes: &[u8]) -> NewFile {
    NewFile {
        id: AttachmentId::from_uuid(Uuid::now_v7()),
        name: name.to_owned(),
        source: FileSource::Memory(Arc::from(bytes)),
    }
}

async fn send(engine: &Engine, to: AttachTo, file: &NewFile) -> Result<(), UploadError> {
    let going = engine.send_file(to, file.clone());
    tokio::time::timeout(WAIT, going.done)
        .await
        .unwrap()
        .unwrap()
}

async fn with_project(engine: &Engine) -> ProjectId {
    let id = ProjectId::from_uuid(Uuid::now_v7());
    engine
        .mutate(Op::CreateProject {
            id,
            key: "WEB".into(),
            name: "Web".into(),
            color: "#5b5bd6".into(),
            visibility: Visibility::Private,
            states: Vec::new(),
        })
        .unwrap();
    wait_for(engine, "the project", |m| m.pending() == 0).await;
    id
}

async fn connection(engine: &Engine, wanted: Connection) {
    let mut status = engine.watch();
    let there = status.wait_for(|status| status.connection == wanted);
    tokio::time::timeout(WAIT, there).await.unwrap().unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_is_sent_from_the_disk_and_saved_again(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (token, _) = session(&pool, ada).await;
    let (dir, other) = (Dir::new(), Dir::new());
    let (cache, cache_b) = (dir.cache(), other.cache());
    let a = engine(server, workspace, ada, &token, &cache);
    let to = AttachTo::Project(with_project(&a).await);

    let bytes: Vec<u8> = (0..3_000_000u32)
        .map(|n| b'a' + u8::try_from(n % 23).unwrap())
        .collect();
    let source = other.0.join("big one.txt");
    std::fs::write(&source, &bytes).unwrap();
    let file = NewFile {
        source: FileSource::Disk(source),
        ..new_file("big one.txt", b"")
    };
    let going = a.send_file(to, file.clone());
    assert_eq!(going.done.await, Some(Ok(())));
    let so_far = *going.sent.borrow();
    assert_eq!((so_far.bytes, so_far.of), (3_000_000, Some(3_000_000)));
    assert_eq!(send(&a, to, &file).await, Ok(()), "sent again, kept once");
    wait_for(&a, "its row", |m| m.attachment(file.id).is_some()).await;

    let saved = other.0.join("saved.txt");
    a.save_file(file.id, saved.clone()).await.unwrap().unwrap();
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    #[cfg(windows)]
    {
        let mark = std::fs::read_to_string(format!("{}:Zone.Identifier", saved.display()));
        assert!(mark.unwrap().contains("ZoneId=3"));
    }
    let parts = std::fs::read_dir(&other.0).unwrap().flatten();
    let parts = parts.filter(|e| e.path().extension().is_some_and(|e| e == "part"));
    assert_eq!(parts.count(), 0, "nothing unfinished is left");

    let start = a.file(file.id, FilePart::Start).await.unwrap().unwrap();
    assert_eq!(start.bytes, bytes[..1024 * 1024]);
    let b = engine(server, workspace, ada, &token, &cache_b);
    let opened = b.file_for_program(file.id, "..\\big one.txt".to_owned());
    let opened = opened.await.unwrap().unwrap();
    assert_eq!(opened.file_name().unwrap(), "big one.txt");
    assert!(opened.starts_with(other.0.join("cache.seen")));
    let rights = std::fs::metadata(&opened).unwrap().permissions();
    assert!(
        rights.readonly(),
        "nobody saves work where it is cleared away"
    );
    let again = b.file_for_program(file.id, "big one.txt".to_owned());
    assert!(again.await.unwrap().unwrap().exists());
    assert!(!opened.exists(), "the earlier copy goes");
    let page = b.file_for_program(file.id, "page.html".to_owned());
    assert!(matches!(page.await, Some(Err(FileError::Program))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_seen_shows_without_a_connection_until_it_is_erased(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let proxy = Proxy::start(start(pool.clone()).await).await;
    let (token, _) = session(&pool, ada).await;
    let dir = Dir::new();
    let cache = dir.cache();
    let a = engine(proxy.addr, workspace, ada, &token, &cache);
    let to = AttachTo::Project(with_project(&a).await);
    let (seen, unseen) = (new_file("a.txt", b"hello"), new_file("b.txt", b"later"));
    for file in [&seen, &unseen] {
        send(&a, to, file).await.unwrap();
        wait_for(&a, "its row", |m| m.attachment(file.id).is_some()).await;
    }
    let text = async |id| a.file(id, FilePart::Start).await.unwrap();
    assert_eq!(text(seen.id).await.unwrap().bytes, b"hello");
    let about = a.file_details(seen.id).await.unwrap().unwrap();
    assert_eq!((about.kind, about.size), (FileKind::Text, 5));
    let copy = FileCopy {
        size: CopySize::Small,
        square: false,
        page: None,
    };
    let copy = a.file(seen.id, FilePart::Copy(copy)).await;
    assert!(matches!(copy, Some(Err(FileError::NoPreview))));

    proxy.refuse(true);
    proxy.cut();
    connection(&a, Connection::Offline).await;
    assert_eq!(text(seen.id).await.unwrap().bytes, b"hello");
    assert!(a.file_details(seen.id).await.unwrap().is_ok());
    assert!(matches!(text(unseen.id).await, Err(FileError::NotHere)));
    // The trash works without a connection too.
    let trash = |archived| Op::ArchiveAttachment {
        id: seen.id,
        archived,
    };
    a.mutate(trash(true)).unwrap();
    assert!(a.model().attachment(seen.id).unwrap().archived);
    a.mutate(trash(false)).unwrap();
    a.mutate(trash(true)).unwrap();

    proxy.refuse(false);
    a.retry();
    wait_for(&a, "the outbox", |m| m.pending() == 0).await;
    assert_eq!(dir.kept(), 2);
    a.mutate(Op::EraseAttachment { id: seen.id }).unwrap();
    wait_for(&a, "the erasing", |m| m.pending() == 0).await;
    let gone = async || {
        while dir.kept() > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(WAIT, gone()).await.unwrap();
    assert!(matches!(text(seen.id).await, Err(FileError::Gone)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_erased_task_takes_what_was_kept_of_its_files_along(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (token, _) = session(&pool, ada).await;
    let dir = Dir::new();
    let cache = dir.cache();
    let a = engine(server, workspace, ada, &token, &cache);
    let project = with_project(&a).await;
    let id = IssueId::from_uuid(Uuid::now_v7());
    let state = a.model().states().next().unwrap().id;
    a.mutate(Op::CreateIssue {
        id,
        project,
        title: "Gone soon".into(),
        description_md: String::new(),
        state,
        issue_type: IssueType::Task,
        priority: Priority::Medium,
        assignee: None,
        sort_key: SortKey::between(None, None).unwrap(),
    })
    .unwrap();
    wait_for(&a, "the task", |m| m.pending() == 0).await;
    let file = new_file("a.txt", b"hello");
    send(&a, AttachTo::Issue(id), &file).await.unwrap();
    wait_for(&a, "its row", |m| m.attachment(file.id).is_some()).await;
    a.file(file.id, FilePart::Start).await.unwrap().unwrap();
    assert_eq!(dir.kept(), 1);
    a.mutate(Op::UpdateIssue {
        id,
        patch: IssuePatch {
            archived: Some(true),
            ..IssuePatch::default()
        },
    })
    .unwrap();
    a.mutate(Op::PurgeIssue { id }).unwrap();
    wait_for(&a, "the erasing", |m| {
        m.issue(id).is_none() && m.pending() == 0
    })
    .await;
    let gone = async || {
        while dir.kept() > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(WAIT, gone()).await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_the_server_would_refuse_is_not_sent(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let (token, _) = session(&pool, ada).await;
    let dir = Dir::new();
    let cache = dir.cache();
    let a = engine(server, workspace, ada, &token, &cache);
    let to = AttachTo::Project(with_project(&a).await);
    let refused = async |name: &str, bytes: &[u8]| {
        let file = new_file(name, bytes);
        let going = a.send_file(to, file);
        let done = going.done.await.unwrap();
        assert_eq!(going.sent.borrow().bytes, 0, "{name} was not sent");
        done.unwrap_err()
    };
    assert_eq!(refused("a.txt", b"").await, UploadError::Empty);
    assert_eq!(refused("a.exe", b"x").await, UploadError::Program);
    assert_eq!(refused("a.txt", b"MZ\x90\0").await, UploadError::Program);
    let rules = domain::FileRules {
        max_bytes: Some(1_048_576),
        kinds: Some(vec![FileKind::Picture]),
        ..domain::FileRules::default()
    };
    let put = async |rules: &domain::FileRules| {
        let url = format!("http://{server}/workspaces/{workspace}/file-settings");
        let request = reqwest::Client::new().put(url).bearer_auth(&token);
        let answer = request.json(rules).send().await.unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
    };
    put(&rules).await;
    assert_eq!(refused("a.txt", b"words").await, UploadError::Kind);
    let any = domain::FileRules {
        kinds: None,
        ..rules
    };
    put(&any).await;
    let large = vec![b'a'; 1_048_577];
    let error = refused("a.txt", &large).await;
    assert_eq!(error, UploadError::TooLarge { largest: 1_048_576 });
    assert_eq!(error.to_string(), "files here can be at most 1 MB");

    let missing = NewFile {
        source: FileSource::Disk(dir.0.join("not there.txt")),
        ..new_file("not there.txt", b"")
    };
    assert_eq!(send(&a, to, &missing).await, Err(UploadError::Unreadable));

    // Someone who only looks at the project.
    let dev = member(&pool, workspace, "dev", "member").await;
    let (devs, _) = session(&pool, dev).await;
    let other = Dir::new();
    let cache_b = other.cache();
    let b = engine(server, workspace, dev, &devs, &cache_b);
    connection(&b, Connection::Online).await;
    let photo = new_file("a.png", b"\x89PNG\r\n\x1a\nrest");
    assert_eq!(send(&b, to, &photo).await, Err(UploadError::NotAllowed));
}
