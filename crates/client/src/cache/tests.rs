use std::time::Instant;

use domain::{
    ChannelId, Filter, Grouping, IssueId, IssueType, Layout, Order, Priority, ProjectId, SortKey,
    UserId, ViewId, Visibility, WorkflowStateId,
};
use protocol::{Change, IssueRow, ProjectRow, Row, ViewRow, encode_row};
use uuid::Uuid;

use super::*;

struct TempFile(std::path::PathBuf);

impl TempFile {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("loomis-cache-{}.sqlite", Uuid::now_v7())))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            std::fs::remove_file(format!("{}{suffix}", self.0.display())).ok();
        }
    }
}

fn project(n: u128) -> Row {
    Row::Project(ProjectRow {
        id: ProjectId::from_uuid(Uuid::from_u128(n)),
        key: format!("P{n}"),
        name: format!("Project {n}"),
        color: "#5E6AD2".into(),
        lead: None,
        visibility: Visibility::Public,
        archived: false,
        start: None,
        target: None,
        health: None,
        linked_moves: domain::LinkedMoves::IfNeeded,
    })
}

fn issue(n: u128, title: &str) -> Row {
    Row::Issue(IssueRow {
        id: IssueId::from_uuid(Uuid::from_u128(1_000 + n)),
        project: ProjectId::from_uuid(Uuid::from_u128(1)),
        number: u32::try_from(n).unwrap(),
        title: title.into(),
        description_md: String::new(),
        state: WorkflowStateId::from_uuid(Uuid::from_u128(500)),
        issue_type: IssueType::Task,
        priority: Priority::Medium,
        assignee: None,
        sort_key: SortKey::spread(1).unwrap().remove(0),
        archived: false,
        parent: None,
        milestone: None,
        cycle: None,
        labels: Vec::new(),
        due: None,
        due_minute: None,
        estimate: None,
        logged_minutes: 0,
        start: None,
        triage: false,
        dates_locked: false,
        first_start: None,
        first_due: None,
        color: None,
        release: None,
    })
}

fn sorted(mut rows: Vec<Row>) -> Vec<Row> {
    rows.sort_by_key(|row| format!("{row:?}"));
    rows
}

#[test]
fn rows_and_cursor_survive_reopening() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    assert_eq!(
        cache.load().unwrap(),
        (Vec::new(), 0),
        "a new cache is empty"
    );
    let changes = [
        Change {
            sync_id: 5,
            row: project(1),
        },
        Change {
            sync_id: 6,
            row: issue(1, "first"),
        },
        Change {
            sync_id: 7,
            row: issue(1, "renamed"),
        },
    ];
    cache.apply(&changes, 7).unwrap();
    drop(cache);

    let (rows, cursor) = Cache::open(&file.0).unwrap().load().unwrap();
    assert_eq!(cursor, 7);
    assert_eq!(
        sorted(rows),
        sorted(vec![project(1), issue(1, "renamed")]),
        "one row per entity, latest wins"
    );
}

#[test]
fn cache_runs_in_wal_mode() {
    let file = TempFile::new();
    let cache = Cache::open(&file.0).unwrap();
    let mode: String = cache
        .conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
}

#[test]
fn replace_drops_everything_else() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache
        .apply(
            &[Change {
                sync_id: 3,
                row: issue(1, "old"),
            }],
            3,
        )
        .unwrap();
    cache.replace(&[project(2)], 40).unwrap();
    assert_eq!(cache.load().unwrap(), (vec![project(2)], 40));
}

#[test]
fn the_cursor_never_moves_back() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache
        .apply(
            &[Change {
                sync_id: 9,
                row: project(1),
            }],
            9,
        )
        .unwrap();
    cache.apply(&[], 4).unwrap();
    assert_eq!(cache.load().unwrap().1, 9);
}

#[test]
fn rows_from_a_newer_version_are_skipped() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache
        .apply(
            &[
                Change {
                    sync_id: 1,
                    row: Row::Unknown,
                },
                Change {
                    sync_id: 2,
                    row: project(1),
                },
            ],
            2,
        )
        .unwrap();
    cache
        .conn
        .execute(
            "INSERT INTO rows (kind, id, payload) VALUES ('label', x'01', ?1)",
            [encode_row(&Row::Unknown).unwrap()],
        )
        .unwrap();
    assert_eq!(cache.load().unwrap(), (vec![project(1)], 2));
}

#[test]
fn a_cache_from_an_unknown_schema_starts_over() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache
        .apply(
            &[Change {
                sync_id: 8,
                row: project(1),
            }],
            8,
        )
        .unwrap();
    cache
        .conn
        .execute_batch("PRAGMA user_version = 99")
        .unwrap();
    drop(cache);
    assert_eq!(
        Cache::open(&file.0).unwrap().load().unwrap(),
        (Vec::new(), 0)
    );
}

#[test]
#[cfg_attr(debug_assertions, ignore = "budget is for release builds")]
fn cold_load_of_10k_issues_is_under_100_ms() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    let rows: Vec<Row> = (1..=10_000)
        .map(|n| issue(n, "an issue with a typical title"))
        .collect();
    cache.replace(&rows, 10_000).unwrap();
    drop(cache);
    let started = Instant::now();
    let (loaded, cursor) = Cache::open(&file.0).unwrap().load().unwrap();
    let model = crate::model::Model::new(domain::UserId::from_uuid(Uuid::nil()), loaded, cursor);
    let elapsed = started.elapsed();
    eprintln!(
        "cold load of {} rows into the model: {elapsed:?}",
        model.issues().count()
    );
    assert_eq!(model.issues().count(), 10_000);
    assert!(elapsed.as_millis() < 100, "{elapsed:?}");
}

#[test]
fn a_cache_used_by_someone_else_starts_empty() {
    let file = TempFile::new();
    let (ada, bob) = (
        domain::UserId::from_uuid(Uuid::from_u128(1)),
        domain::UserId::from_uuid(Uuid::from_u128(2)),
    );
    let mut cache = Cache::open(&file.0).unwrap();
    cache.claim(ada).unwrap();
    cache
        .apply(
            &[Change {
                sync_id: 4,
                row: project(1),
            }],
            4,
        )
        .unwrap();
    cache.claim(ada).unwrap();
    assert_eq!(
        cache.load().unwrap(),
        (vec![project(1)], 4),
        "same user keeps the rows"
    );
    cache.claim(bob).unwrap();
    assert_eq!(cache.load().unwrap(), (Vec::new(), 0));
}

#[test]
fn remove_deletes_the_database_and_its_journal() {
    let file = TempFile::new();
    {
        let mut cache = Cache::open(&file.0).unwrap();
        cache.apply(&[], 0).unwrap();
        let mut journal = std::fs::read_dir(std::env::temp_dir()).unwrap();
        assert!(journal.any(|entry| {
            entry.unwrap().file_name().to_string_lossy()
                == format!("{}-wal", file.0.file_name().unwrap().to_string_lossy())
        }));
    }
    Cache::remove(&file.0).unwrap();
    for suffix in ["", "-wal", "-shm"] {
        assert!(!std::path::Path::new(&format!("{}{suffix}", file.0.display())).exists());
    }
    Cache::remove(&file.0).unwrap();
}

#[test]
fn saved_views_survive_reopening() {
    let file = TempFile::new();
    let view = Row::View(ViewRow {
        id: ViewId::from_uuid(Uuid::from_u128(7)),
        project: ProjectId::from_uuid(Uuid::from_u128(1)),
        owner: UserId::from_uuid(Uuid::from_u128(3)),
        name: "Mine".into(),
        filter: Filter {
            priorities: vec![Priority::Urgent],
            ..Filter::default()
        },
        grouping: Grouping::Assignee,
        order: Order::Priority,
        layout: Layout::Board,
        archived: false,
    });
    let mut cache = Cache::open(&file.0).unwrap();
    cache
        .apply(
            &[Change {
                sync_id: 3,
                row: view.clone(),
            }],
            3,
        )
        .unwrap();
    drop(cache);
    assert_eq!(
        Cache::open(&file.0).unwrap().load().unwrap(),
        (vec![view], 3)
    );
}

#[test]
fn a_cache_from_before_saved_views_is_refilled() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache.replace(&[project(1)], 9).unwrap();
    cache.conn.pragma_update(None, "user_version", 1).unwrap();
    drop(cache);
    assert_eq!(
        Cache::open(&file.0).unwrap().load().unwrap(),
        (Vec::new(), 0)
    );
}

#[test]
fn a_cache_from_before_repos_had_health_is_refilled() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache.replace(&[project(1)], 9).unwrap();
    // The last version that dropped a repo's health when it stored the row.
    cache.conn.pragma_update(None, "user_version", 6).unwrap();
    drop(cache);
    assert_eq!(
        Cache::open(&file.0).unwrap().load().unwrap(),
        (Vec::new(), 0)
    );
}

#[test]
fn a_purged_issue_leaves_nothing_about_it_behind() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    let gone = IssueId::from_uuid(Uuid::from_u128(1_001));
    let attachment = |n: u128, issue| {
        Row::Attachment(protocol::AttachmentRow {
            id: domain::AttachmentId::from_uuid(Uuid::from_u128(n)),
            issue: Some(issue),
            project: ProjectId::from_uuid(Uuid::from_u128(1)),
            name: "a.txt".into(),
            size: 1,
            mime: "text/plain".into(),
            uploader: UserId::from_uuid(Uuid::from_u128(9)),
            created_ms: 1,
            archived: false,
            folder: None,
        })
    };
    let kept = attachment(2, IssueId::from_uuid(Uuid::from_u128(1_002)));
    let rows = [
        issue(1, "gone"),
        issue(2, "kept"),
        attachment(1, gone),
        kept.clone(),
    ];
    let changes: Vec<Change> = rows
        .into_iter()
        .zip(1..)
        .map(|(row, sync_id)| Change { sync_id, row })
        .collect();
    cache.apply(&changes, 4).unwrap();
    let purged = Row::Purged(protocol::PurgedRow {
        issue: gone,
        project: ProjectId::from_uuid(Uuid::from_u128(1)),
    });
    cache
        .apply(
            &[Change {
                sync_id: 5,
                row: purged,
            }],
            5,
        )
        .unwrap();
    let (stored, cursor) = cache.load().unwrap();
    assert_eq!(
        (sorted(stored), cursor),
        (sorted(vec![issue(2, "kept"), kept]), 5)
    );
}

fn write(title: &str) -> protocol::Mutation {
    protocol::Mutation {
        id: Uuid::now_v7(),
        op: protocol::Op::UpdateIssue {
            id: IssueId::from_uuid(Uuid::from_u128(1)),
            patch: protocol::IssuePatch {
                title: Some(title.into()),
                ..protocol::IssuePatch::default()
            },
        },
    }
}

#[test]
fn queued_writes_come_back_in_order_until_answered() {
    let file = TempFile::new();
    let (a, b, c) = (write("a"), write("b"), write("c"));
    {
        let mut cache = Cache::open(&file.0).unwrap();
        for w in [&a, &b, &c] {
            cache.queue(w).unwrap();
        }
        cache.queue(&b).unwrap();
        cache.unqueue(b.id).unwrap();
        cache.unqueue(Uuid::now_v7()).unwrap();
    }
    let mut cache = Cache::open(&file.0).unwrap();
    assert_eq!(
        cache.queued().unwrap().0,
        vec![a, c],
        "in order, answered ones gone"
    );
}

#[test]
fn queued_writes_outlive_a_schema_change_but_not_another_user() {
    let file = TempFile::new();
    let me = UserId::from_uuid(Uuid::from_u128(7));
    let w = write("offline");
    {
        let mut cache = Cache::open(&file.0).unwrap();
        cache.claim(me).unwrap();
        cache.queue(&w).unwrap();
        cache.conn.pragma_update(None, "user_version", 1).unwrap();
    }
    let mut cache = Cache::open(&file.0).unwrap();
    cache.claim(me).unwrap();
    assert_eq!(
        cache.queued().unwrap().0,
        vec![w.clone()],
        "rows refetch; writes cannot"
    );
    cache.claim(UserId::from_uuid(Uuid::from_u128(8))).unwrap();
    assert_eq!(
        cache.queued().unwrap().0,
        vec![],
        "another user's writes are not sent"
    );
}

#[test]
fn an_unreadable_queued_write_is_skipped() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    let w = write("kept");
    cache
        .conn
        .execute(
            "INSERT INTO outbox (id, payload) VALUES (?1, ?2)",
            params![
                Uuid::now_v7().as_bytes().as_slice(),
                b"not msgpack".as_slice()
            ],
        )
        .unwrap();
    cache.queue(&w).unwrap();
    assert_eq!(cache.queued().unwrap(), (vec![w.clone()], true));
    assert_eq!(cache.queued().unwrap(), (vec![w], false), "told once");
    let left: i64 = cache
        .conn
        .query_row("SELECT count(*) FROM outbox", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 1, "the unreadable one is dropped, not reread forever");
}

#[test]
fn a_deleted_comments_mention_leaves_the_cache() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    let comment = |n: u128| domain::CommentId::from_uuid(Uuid::from_u128(n));
    let mention = |n: u128| {
        Row::Notification(protocol::NotificationRow {
            id: domain::NotificationId::from_uuid(Uuid::from_u128(n)),
            user: UserId::from_uuid(Uuid::from_u128(9)),
            kind: protocol::NotificationKind::Mention,
            issue: IssueId::from_uuid(Uuid::from_u128(1_001)),
            project: ProjectId::from_uuid(Uuid::from_u128(1)),
            comment: Some(comment(n)),
            actor: None,
            created_ms: 1,
            read: false,
        })
    };
    let deleted = Row::Comment(protocol::CommentRow {
        id: comment(1),
        issue: IssueId::from_uuid(Uuid::from_u128(1_001)),
        project: ProjectId::from_uuid(Uuid::from_u128(1)),
        author: UserId::from_uuid(Uuid::from_u128(8)),
        parent: None,
        body_md: String::new(),
        created_ms: 1,
        edited: false,
        archived: true,
    });
    let changes: Vec<Change> = [mention(1), mention(2), deleted]
        .into_iter()
        .zip(1..)
        .map(|(row, sync_id)| Change { sync_id, row })
        .collect();
    cache.apply(&changes, 3).unwrap();
    assert_eq!(cache.load().unwrap(), (vec![mention(2)], 3));
}

#[test]
fn an_ended_session_keeps_only_what_was_not_sent() {
    let file = TempFile::new();
    let me = UserId::from_uuid(Uuid::from_u128(7));
    let w = write("secret plan");
    let mut open = Cache::open(&file.0).unwrap();
    open.claim(me).unwrap();
    open.replace(
        &[Row::Currency(protocol::CurrencyRow { code: "ZQX".into() })],
        9,
    )
    .unwrap();
    open.queue(&w).unwrap();
    assert!(
        Cache::keep_unsent(&file.0).is_err(),
        "not while the engine may still write"
    );
    drop(open);
    Cache::keep_unsent(&file.0).unwrap();
    let left = std::fs::read(&file.0).unwrap();
    assert!(
        !left.windows(3).any(|bytes| bytes == b"ZQX"),
        "not even in the file's free space"
    );
    let mut cache = Cache::open(&file.0).unwrap();
    assert_eq!(cache.load().unwrap(), (vec![], 0), "the rows are gone");
    cache.claim(me).unwrap();
    assert_eq!(cache.queued().unwrap().0, vec![w.clone()]);
    cache.unqueue(w.id).unwrap();
    drop(cache);
    Cache::keep_unsent(&file.0).unwrap();
    assert!(!file.0.exists(), "nothing waiting, nothing kept");
    Cache::keep_unsent(&file.0).unwrap();
    assert!(!file.0.exists());

    std::fs::write(&file.0, [7; 4096]).unwrap();
    Cache::keep_unsent(&file.0).unwrap();
    assert!(!file.0.exists(), "a damaged cache holds nothing to send");
}

fn began(text: &str) -> Changed {
    let place = (ChannelId::from_uuid(Uuid::from_u128(50)), None);
    let draft = Draft {
        text: text.into(),
        reply_to: Some(MessageId::from_uuid(Uuid::from_u128(60))),
        quiet: true,
    };
    Changed::Draft(place, Some(draft))
}

#[test]
fn drafts_and_emoji_outlive_the_rows_but_not_their_person() {
    let file = TempFile::new();
    let me = UserId::from_uuid(Uuid::from_u128(7));
    let mut cache = Cache::open(&file.0).unwrap();
    cache.claim(me).unwrap();
    let Changed::Draft(place, Some(draft)) = began("ZQX") else {
        panic!("a draft");
    };
    let thread = (place.0, Some(MessageId::from_uuid(Uuid::from_u128(61))));
    let used = Used {
        uses: 3,
        last_ms: 5,
    };
    let changes = [
        began("Z"),
        began("ZQX"),
        Changed::Draft(thread, Some(Draft::default())),
        Changed::Used("🦩", used),
        Changed::Tone(Tone::Dark),
    ];
    cache.keep_device(&changes).unwrap();
    cache.replace(&[], 9).unwrap();
    // An older build's rows are dropped, what somebody wrote is not.
    cache.conn.pragma_update(None, "user_version", 1).unwrap();
    drop(cache);

    let mut cache = Cache::open(&file.0).unwrap();
    cache.claim(me).unwrap();
    let device = cache.device().unwrap();
    assert_eq!(device.draft(place), Some(draft));
    assert_eq!(device.draft(thread), Some(Draft::default()));
    assert_eq!(device.often_used()[0], "🦩");
    assert_eq!(device.tone(), Tone::Dark);
    cache.keep_device(&[Changed::Draft(place, None)]).unwrap();
    let device = cache.device().unwrap();
    assert_eq!(device.draft(place), None);
    assert!(device.draft(thread).is_some(), "a thread has its own");

    cache.claim(UserId::from_uuid(Uuid::from_u128(8))).unwrap();
    let device = cache.device().unwrap();
    assert!(!device.has_draft(place.0));
    assert_ne!(device.often_used()[0], "🦩");
    assert_eq!(device.tone(), Tone::None);
}

#[test]
fn an_ended_session_leaves_no_draft_behind() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache.claim(UserId::from_uuid(Uuid::from_u128(7))).unwrap();
    cache.keep_device(&[began("ZQX")]).unwrap();
    cache.queue(&write("not sent")).unwrap();
    drop(cache);
    Cache::keep_unsent(&file.0).unwrap();
    let left = std::fs::read(&file.0).unwrap();
    assert!(!left.windows(3).any(|bytes| bytes == b"ZQX"));
}

#[test]
fn how_far_someone_read_goes_back_only_when_marked_unread() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    let read = |sync_id, up_to, back| Change {
        sync_id,
        row: Row::ChannelRead(protocol::ChannelReadRow {
            channel: ChannelId::from_uuid(Uuid::from_u128(50)),
            user: UserId::from_uuid(Uuid::from_u128(2)),
            up_to,
            back,
        }),
    };
    let mut kept = |change: Change| {
        cache.apply(&[change], 9).unwrap();
        match cache.load().unwrap().0.as_slice() {
            [Row::ChannelRead(row)] => row.up_to,
            rows => panic!("{rows:?}"),
        }
    };
    assert_eq!(kept(read(1, 5, false)), 5);
    assert_eq!(kept(read(2, 3, false)), 5);
    assert_eq!(kept(read(3, 7, false)), 7);
    assert_eq!(kept(read(4, 2, true)), 2);
    assert_eq!(kept(read(5, 1, false)), 2);
    assert_eq!(kept(read(6, 4, false)), 4);
}

#[test]
fn a_cache_from_before_voice_channels_is_refilled() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    cache.replace(&[project(1)], 9).unwrap();
    // 0.2.0 stored a voice channel as a text channel.
    cache.conn.pragma_update(None, "user_version", 12).unwrap();
    drop(cache);
    assert_eq!(
        Cache::open(&file.0).unwrap().load().unwrap(),
        (Vec::new(), 0)
    );
}

#[test]
fn an_erased_file_leaves_the_cache() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    let attachment = |n: u128| protocol::AttachmentRow {
        id: domain::AttachmentId::from_uuid(Uuid::from_u128(n)),
        issue: None,
        project: ProjectId::from_uuid(Uuid::from_u128(1)),
        name: "a.txt".into(),
        size: 1,
        mime: "text/plain".into(),
        uploader: UserId::from_uuid(Uuid::from_u128(9)),
        created_ms: 1,
        archived: true,
        folder: None,
    };
    let (gone, kept) = (attachment(1), attachment(2));
    let changes: Vec<Change> = [
        Row::Attachment(gone.clone()),
        Row::Attachment(kept.clone()),
        Row::FilePurged(protocol::FilePurgedRow {
            id: gone.id,
            project: gone.project,
        }),
    ]
    .into_iter()
    .zip(1..)
    .map(|(row, sync_id)| Change { sync_id, row })
    .collect();
    cache.apply(&changes, 3).unwrap();
    assert_eq!(cache.load().unwrap(), (vec![Row::Attachment(kept)], 3));
}

/// A released app reads what a newer one saved, and the other way round.
#[test]
fn a_filter_without_milestones_is_written_as_before() {
    let text = serde_json::to_string(&domain::Filter::default()).unwrap();
    assert_eq!(
        text,
        r#"{"states":[],"priorities":[],"assignees":[],"types":[]}"#
    );
    assert_eq!(
        serde_json::from_str::<domain::Filter>(&text).unwrap(),
        domain::Filter::default()
    );
}

#[test]
fn what_is_deleted_is_not_left_in_the_file() {
    let file = TempFile::new();
    let mut cache = Cache::open(&file.0).unwrap();
    let words = |text: &str| write(text);
    let queued: Vec<_> = (0..50)
        .map(|n| words(&format!("QXZ words nobody may read later {n}")))
        .collect();
    for mutation in &queued {
        cache.queue(mutation).unwrap();
    }
    for mutation in &queued {
        cache.unqueue(mutation.id).unwrap();
    }
    drop(cache);
    let left = std::fs::read(&file.0).unwrap();
    assert!(!left.windows(3).any(|bytes| bytes == b"QXZ"));
}

/// Whether the file at `path`, or the log beside it, holds `words`.
fn holds(path: &Path, words: &[u8]) -> bool {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    [path.as_os_str(), log.as_os_str()].iter().any(|file| {
        let kept = std::fs::read(file).unwrap_or_default();
        kept.windows(words.len()).any(|part| part == words)
    })
}

#[test]
fn a_sealed_cache_shows_no_word_and_loses_nothing_unsent() {
    let store: std::sync::Arc<keyring_core::CredentialStore> =
        keyring_core::mock::Store::new().unwrap();
    let seal = |name: &str| Seal::of(&store, name).unwrap();
    let file = TempFile::new();
    let user = UserId::from_uuid(Uuid::now_v7());
    let place = (ChannelId::from_uuid(Uuid::now_v7()), None);
    let draft = |text: &str| Draft {
        text: text.to_owned(),
        reply_to: None,
        quiet: true,
    };
    let queued = write("QXZ not sent yet");
    {
        // As an older Loomis left it.
        let mut cache = Cache::open(&file.0).unwrap();
        cache.claim(user).unwrap();
        cache.queue(&queued).unwrap();
        let begun = Changed::Draft(place, Some(draft("QXZ begun")));
        cache.keep_device(&[begun]).unwrap();
    }
    assert!(holds(&file.0, b"QXZ"), "the test looks in the right place");

    let mut cache = Cache::open(&file.0).unwrap().sealed(seal("one")).unwrap();
    cache.claim(user).unwrap();
    assert_eq!(cache.queued().unwrap(), (vec![queued.clone()], false));
    let kept = |cache: &Cache| cache.device().unwrap().draft(place);
    assert_eq!(kept(&cache), Some(draft("QXZ begun")));
    let later = write("QXZ written since");
    cache.queue(&later).unwrap();
    let begun = Changed::Draft(place, Some(draft("QXZ begun again")));
    cache.keep_device(&[begun]).unwrap();
    assert!(!holds(&file.0, b"QXZ"));
    drop(cache);
    assert!(!holds(&file.0, b"QXZ"));

    // A session that ended needs no key to leave only what was not sent.
    Cache::keep_unsent(&file.0).unwrap();
    let mut cache = Cache::open(&file.0).unwrap().sealed(seal("one")).unwrap();
    assert_eq!(cache.queued().unwrap(), (vec![queued, later], false));
    assert_eq!(kept(&cache), None);
    drop(cache);

    // Another key opens nothing. What was lost is told once, and the cache can be used again.
    let mut cache = Cache::open(&file.0).unwrap().sealed(seal("two")).unwrap();
    assert_eq!(cache.queued().unwrap(), (Vec::new(), true));
    assert_eq!(cache.queued().unwrap(), (Vec::new(), false));
    cache.queue(&write("anew")).unwrap();
    assert_eq!(cache.queued().unwrap().0.len(), 1);
}
