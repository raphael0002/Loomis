#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use std::path::PathBuf;

use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, start, state_in,
};
use domain::{
    ChannelId, ChannelKind, CommentId, Day, IssueId, MessageId, ProjectId, ProjectRole, SortKey,
    StatusCategory, UserId, Visibility, WorkflowStateId, WorkspaceId, direct_channel,
};
use protocol::{
    Assignee, Change, EmailChoices, IssuePatch, NotificationKind, NotificationRow, Op, Row,
    WeekNoticeKind, WeekNoticeRow,
};
use server::{HookReach, Mailer, bootstrap, run_due_jobs_with};
use sqlx::PgPool;
use uuid::Uuid;

/// Ada owns the workspace and made WEB-1 "Login", which is Ben's. Cleo commented on it once.
struct Fixture {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    ada: UserId,
    owner: Client,
    ben: UserId,
    bens: Client,
    cleo: UserId,
    cleos: Client,
    project: ProjectId,
    issue: IssueId,
    doing: WorkflowStateId,
    done: WorkflowStateId,
    /// Where the emails go.
    out: PathBuf,
}

async fn fixture(pool: PgPool) -> Fixture {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme & Sons")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let ben = member(&pool, workspace, "ben", "member").await;
    let cleo = member(&pool, workspace, "cleo", "member").await;
    let mut clients = Vec::new();
    for user in [ada, ben, cleo] {
        let token = session(&pool, user).await;
        let mut client = Client::connect(&server, workspace, &token).await;
        client.hello(0).await;
        clients.push(client);
    }
    let [mut owner, bens, cleos] = <[Client; 3]>::try_from(clients).ok().unwrap();
    let (project, issue) = new_ids();
    owner
        .ack(project_op(project, "WEB", Visibility::Public))
        .await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    let todo = state_in(&states, StatusCategory::Todo);
    owner.ack(issue_op(issue, project, todo.id, "Login")).await;
    let mut f = Fixture {
        pool,
        server,
        workspace,
        ada,
        owner,
        ben,
        bens,
        cleo,
        cleos,
        project,
        issue,
        doing: state_in(&states, StatusCategory::InProgress).id,
        done: state_in(&states, StatusCategory::Done).id,
        out: std::env::temp_dir().join(format!("loomis-notices-{}", Uuid::now_v7())),
    };
    f.let_in(Some(ProjectRole::Member)).await;
    let patch = IssuePatch {
        assignee: Some(Assignee::User(ben)),
        ..IssuePatch::default()
    };
    f.owner.ack(Op::UpdateIssue { id: issue, patch }).await;
    f.cleos.ack(comment(issue, "Which button?")).await;
    // What that told Ada and Ben is not what these tests are about.
    f.exec("DELETE FROM notifications").await;
    f
}

fn comment(issue: IssueId, body: &str) -> Op {
    Op::CreateComment {
        id: CommentId::from_uuid(Uuid::now_v7()),
        issue,
        parent: None,
        body_md: body.into(),
    }
}

impl Fixture {
    async fn exec(&self, sql: &str) {
        scoped_exec(&self.pool, self.workspace, sql, &[]).await;
    }

    /// Puts Ben and Cleo in the project, or takes them out.
    async fn let_in(&mut self, role: Option<ProjectRole>) {
        for user in [self.ben, self.cleo] {
            let project = self.project;
            self.owner
                .ack(Op::SetProjectRole {
                    project,
                    user,
                    role,
                })
                .await;
        }
    }

    /// What is in `user`'s Inbox, as a new device of theirs gets it.
    async fn inbox(&self, user: UserId) -> (Vec<NotificationRow>, Vec<WeekNoticeRow>) {
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        let (mut tasks, mut weeks) = (Vec::new(), Vec::new());
        for row in client.hello(0).await.rows {
            match row {
                Row::Notification(row) => tasks.push(row),
                Row::WeekNotice(row) => weeks.push(row),
                _ => {}
            }
        }
        (tasks, weeks)
    }

    async fn kinds(&self, user: UserId) -> Vec<NotificationKind> {
        (self.inbox(user).await.0.iter())
            .map(|row| row.kind)
            .collect()
    }

    async fn move_to(&mut self, state: WorkflowStateId) {
        let id = self.issue;
        let sort_key = SortKey::try_from("a5".to_owned()).unwrap();
        self.owner
            .ack(Op::MoveIssue {
                id,
                state,
                sort_key,
            })
            .await;
    }

    /// Runs the jobs as they stand, and returns the emails they sent.
    async fn send(&self) -> Vec<String> {
        self.exec("UPDATE jobs SET run_at = now()").await;
        run_due_jobs_with(&self.pool, Mailer::local(&self.out), HookReach::Public)
            .await
            .unwrap();
        let Ok(files) = std::fs::read_dir(&self.out) else {
            return Vec::new();
        };
        let mut sent = Vec::new();
        for file in files {
            let path = file.unwrap().path();
            sent.push(std::fs::read_to_string(&path).unwrap());
            std::fs::remove_file(path).unwrap();
        }
        sent.sort();
        sent
    }

    /// As `send`, once everything so far has waited long enough.
    async fn send_later(&self) -> Vec<String> {
        self.exec("UPDATE notifications SET mail_at = mail_at - interval '11 minutes'")
            .await;
        self.exec("UPDATE messages SET created_at = created_at - interval '11 minutes'")
            .await;
        self.send().await
    }

    async fn choose(&self, user: UserId, choices: EmailChoices) -> u16 {
        reqwest::Client::new()
            .put(self.email_url())
            .bearer_auth(session(&self.pool, user).await)
            .json(&choices)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    fn email_url(&self) -> String {
        format!("{}/workspaces/{}/email", self.server.http, self.workspace)
    }
}

const ALL: EmailChoices = EmailChoices {
    tasks: true,
    chat: true,
    github: true,
    timesheets: true,
};

/// The emails to `name`.
fn to<'a>(sent: &'a [String], name: &str) -> Vec<&'a String> {
    let line = format!("To: {name}@example.com");
    sent.iter().filter(|mail| mail.contains(&line)).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_comment_tells_whose_task_it_is_and_who_wrote_before(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    f.bens.ack(comment(f.issue, "The blue one")).await;
    assert_eq!(f.kinds(f.ada).await, [NotificationKind::Comment]);
    assert_eq!(f.kinds(f.cleo).await, [NotificationKind::Comment]);
    assert_eq!(f.kinds(f.ben).await, [], "the author");

    // Named: told of that, not of the comment as well.
    f.bens.ack(comment(f.issue, "@cleo look")).await;
    let kinds = f.kinds(f.cleo).await;
    assert_eq!(
        kinds,
        [NotificationKind::Mention, NotificationKind::Comment],
        "the newest first"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_lost_the_project_hears_nothing_more_of_it(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    f.let_in(None).await;
    f.owner.ack(comment(f.issue, "Only for us")).await;
    f.move_to(f.doing).await;
    let told = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notifications");
    let mut tx = f.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(f.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(told.fetch_one(&mut *tx).await.unwrap(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_moved_task_is_one_notice_until_it_is_read(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    f.move_to(f.doing).await;
    let (first, _) = f.inbox(f.ben).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].kind, NotificationKind::Moved);
    assert_eq!(first[0].actor, Some(f.ada));
    assert_eq!(f.kinds(f.ada).await, [], "she moved it herself");
    assert_eq!(f.kinds(f.cleo).await, [], "a comment does not make it hers");

    f.move_to(f.done).await;
    let (again, _) = f.inbox(f.ben).await;
    assert_eq!(again.len(), 1, "the same notice, renewed");
    assert_eq!(again[0].id, first[0].id);
    assert!(again[0].created_ms > first[0].created_ms);

    let ids = vec![first[0].id];
    f.bens.ack(Op::ReadNotifications { ids, read: true }).await;
    f.move_to(f.doing).await;
    assert_eq!(f.inbox(f.ben).await.0.len(), 2, "it was read: a new one");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_tells_who_decides_it_then_its_person(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    let monday = Day::from_ymd(2026, 7, 6).unwrap();
    f.bens
        .ack(Op::SubmitWeek {
            week_start: monday,
            note: String::new(),
        })
        .await;
    let week = |change: &Change| matches!(change.row, Row::WeekNotice(_));
    let seen = f.owner.changes_until(week).await;
    let live = seen.iter().find(|change| week(change)).unwrap().row.clone();
    let (_, weeks) = f.inbox(f.ada).await;
    assert_eq!(weeks.len(), 1);
    assert_eq!(
        live,
        Row::WeekNotice(weeks[0]),
        "at once and on a new device"
    );
    assert_eq!(weeks[0].kind, WeekNoticeKind::Submitted);
    assert_eq!((weeks[0].owner, weeks[0].week_start), (f.ben, monday));
    assert_eq!(f.inbox(f.cleo).await.1, [], "a member decides nothing");
    assert_eq!(f.inbox(f.ben).await.1, []);

    f.owner
        .ack(Op::DecideWeek {
            user: f.ben,
            week_start: monday,
            approved: false,
            note: String::new(),
            minutes: None,
        })
        .await;
    let (_, weeks) = f.inbox(f.ben).await;
    assert_eq!(weeks.len(), 1);
    assert_eq!(weeks[0].kind, WeekNoticeKind::Rejected);

    // Read and unread like any other, and only by its person.
    let ids = vec![weeks[0].id];
    let read = |read| Op::ReadNotifications {
        ids: ids.clone(),
        read,
    };
    f.bens.ack(read(true)).await;
    assert!(f.inbox(f.ben).await.1[0].read);
    f.bens.ack(read(true)).await;
    f.bens.ack(read(false)).await;
    assert!(!f.inbox(f.ben).await.1[0].read);
    f.cleos.reject(read(true)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_email_tells_once_of_everything_unread_after_a_while(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    f.owner
        .ack(comment(f.issue, "Use <b>the</b> **blue** one"))
        .await;
    f.move_to(f.doing).await;
    assert_eq!(f.send().await, Vec::<String>::new(), "not yet");

    let sent = f.send_later().await;
    let bens = to(&sent, "ben");
    assert_eq!(bens.len(), 1, "one email for both: {sent:?}");
    let mail = bens[0];
    assert!(mail.contains("2 updates in Acme & Sons"), "{mail}");
    assert!(mail.contains("commented on WEB-1"), "{mail}");
    assert!(mail.contains("moved WEB-1 to In progress"), "{mail}");
    assert!(mail.contains("Login"), "{mail}");
    assert!(
        mail.contains("Use &lt;b&gt;the&lt;/b&gt; blue one"),
        "escaped: {mail}"
    );
    assert!(
        mail.contains(&format!("/open/{}/WEB-1", f.workspace)),
        "{mail}"
    );
    assert_eq!(f.send_later().await, Vec::<String>::new(), "told once");
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_was_read_archived_or_left_is_not_emailed(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    f.owner.ack(comment(f.issue, "Read in the app")).await;
    let ids = (f.inbox(f.ben).await.0.iter()).map(|n| n.id).collect();
    f.bens.ack(Op::ReadNotifications { ids, read: true }).await;
    assert_eq!(to(&f.send_later().await, "ben"), Vec::<&String>::new());

    // About a project they were taken out of since.
    f.owner.ack(comment(f.issue, "Then it closed")).await;
    f.let_in(None).await;
    assert_eq!(f.send_later().await, Vec::<String>::new());
    f.let_in(Some(ProjectRole::Member)).await;
    assert_eq!(f.send_later().await, Vec::<String>::new(), "settled");

    f.owner.ack(comment(f.issue, "Then they left")).await;
    f.exec("UPDATE memberships SET status = 'archived' WHERE role = 'member'")
        .await;
    assert_eq!(f.send_later().await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_direct_message_is_emailed_and_a_channels_is_not(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    let say = |channel, text: &str, mentions| Op::PostMessage {
        id: MessageId::from_uuid(Uuid::now_v7()),
        channel,
        thread: None,
        text: text.into(),
        mentions,
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout: None,
    };
    let general = ChannelId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateChannel {
            id: general,
            kind: ChannelKind::Private,
            name: "launch".into(),
            topic: String::new(),
            members: vec![f.ben, f.cleo],
            voice: false,
        })
        .await;
    f.owner.ack(Op::OpenDirect { user: f.ben }).await;
    let direct = direct_channel(f.ada, f.ben);
    f.owner.ack(say(general, "Lunch is here", vec![])).await;
    assert_eq!(f.send_later().await, Vec::<String>::new(), "not to all");

    f.owner.ack(say(direct, "Call me", vec![])).await;
    f.owner.ack(say(general, "@ben yours", vec![f.ben])).await;
    let sent = f.send_later().await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("sent you a message"), "{}", sent[0]);
    assert!(sent[0].contains("Call me"), "{}", sent[0]);
    assert!(sent[0].contains("mentioned you in #launch"), "{}", sent[0]);
    assert_eq!(f.send_later().await, Vec::<String>::new(), "told once");

    // Reading the channel does not read an answer in a thread of it.
    let ask = say(general, "Who is in?", vec![]);
    let Op::PostMessage { id: thread, .. } = &ask else {
        unreachable!()
    };
    let thread = *thread;
    f.bens.ack(ask).await;
    let mut answer = say(general, "Me", vec![]);
    if let Op::PostMessage { thread: to, .. } = &mut answer {
        *to = Some(thread);
    }
    f.owner.ack(answer).await;
    f.owner.ack(say(general, "Later news", vec![])).await;
    f.bens
        .ack(Op::ReadChannel {
            channel: general,
            up_to: 5,
        })
        .await;
    let sent = f.send_later().await;
    assert_eq!(to(&sent, "ben").len(), 1, "{sent:?}");
    assert!(sent[0].contains("replied to you in #launch"), "{}", sent[0]);

    // Read in the app before it was due.
    f.owner.ack(say(direct, "Never mind", vec![])).await;
    f.bens
        .ack(Op::ReadChannel {
            channel: direct,
            up_to: 2,
        })
        .await;
    assert_eq!(f.send_later().await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_choose_what_they_get_by_email(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    let token = session(&f.pool, f.ben).await;
    let http = reqwest::Client::new();
    let asked = http.get(f.email_url()).bearer_auth(&token).send().await;
    let choices: EmailChoices = asked.unwrap().json().await.unwrap();
    assert_eq!(choices, ALL);
    let stranger = http.get(f.email_url()).send().await.unwrap();
    assert_eq!(stranger.status(), 401);

    let none = EmailChoices {
        tasks: false,
        ..ALL
    };
    assert_eq!(f.choose(f.ben, none).await, 204);
    f.owner.ack(comment(f.issue, "Quietly")).await;
    let sent = f.send_later().await;
    assert_eq!(to(&sent, "ben"), Vec::<&String>::new());
    assert_eq!(to(&sent, "cleo").len(), 1, "her own choice");

    // Cleo turns it off from the email, signed in nowhere.
    let mail = to(&sent, "cleo")[0];
    let path = format!("/email/{}/", f.workspace);
    let link = mail.split(&path).nth(1).unwrap();
    let link: String = link.chars().take(36).collect();
    let page = format!("{}{path}{link}", f.server.http);
    let opened = http.get(&page).send().await.unwrap();
    assert_eq!(opened.status(), 200);
    let html = opened.text().await.unwrap();
    assert!(html.contains("Acme &amp; Sons"), "{html}");
    assert_eq!(
        html.matches(" checked").count(),
        4,
        "opening changes nothing"
    );
    let form = [("chosen", "1"), ("chat", "on")];
    assert_eq!(
        http.post(&page).form(&form).send().await.unwrap().status(),
        200
    );
    f.owner.ack(comment(f.issue, "And now?")).await;
    assert_eq!(f.send_later().await, Vec::<String>::new());
    let html = http.get(&page).send().await.unwrap().text().await.unwrap();
    assert_eq!(html.matches(" checked").count(), 1);

    // A mail program's own button: all of it, also in the encoding most of them use.
    let button = "--x\r\nContent-Disposition: form-data; name=\"List-Unsubscribe\"\r\n\r\n\
                  One-Click\r\n--x--\r\n";
    let posted = http
        .post(&page)
        .header("content-type", "multipart/form-data; boundary=x")
        .body(button);
    assert_eq!(posted.send().await.unwrap().status(), 200);
    let html = http.get(&page).send().await.unwrap().text().await.unwrap();
    assert_eq!(html.matches(" checked").count(), 0);
    let form = [("chosen", "1"), ("chat", "on")];
    http.post(&page).form(&form).send().await.unwrap();
    let form = [("List-Unsubscribe", "One-Click")];
    assert_eq!(
        http.post(&page).form(&form).send().await.unwrap().status(),
        200
    );
    let html = http.get(&page).send().await.unwrap().text().await.unwrap();
    assert_eq!(html.matches(" checked").count(), 0);

    let wrong = format!("{}{path}{}", f.server.http, Uuid::now_v7());
    assert_eq!(http.get(&wrong).send().await.unwrap().status(), 404);
    assert_eq!(http.post(&wrong).send().await.unwrap().status(), 404);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_page_an_email_opens_leads_into_the_app(pool: PgPool) {
    let f = Box::pin(fixture(pool)).await;
    let http = reqwest::Client::new();
    let open = |what: &str| {
        let url = format!("{}/open/{}/{what}", f.server.http, f.workspace);
        http.get(url).send()
    };
    let page = open("WEB-1").await.unwrap();
    assert_eq!(page.status(), 200);
    let html = page.text().await.unwrap();
    let link = format!("loomis://open/{}/WEB-1", f.workspace);
    assert!(html.contains(&link), "{html}");
    assert!(!html.contains("Login"), "it knows nothing of the task");
    assert_eq!(open("chat").await.unwrap().status(), 200);
    assert_eq!(open("timesheet").await.unwrap().status(), 200);
    assert_eq!(open("%22%3E%3Cb%3E").await.unwrap().status(), 404);
    assert_eq!(open("web-1").await.unwrap().status(), 404);
}

/// Nothing about money may ever be in an email.
#[sqlx::test(migrations = "../../migrations")]
async fn an_email_about_a_week_says_nothing_of_its_hours_or_cost(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    f.bens
        .ack(Op::SubmitWeek {
            week_start: Day::from_ymd(2026, 7, 6).unwrap(),
            note: "Cost 4000 EUR".into(),
        })
        .await;
    let sent = f.send_later().await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("To: ada@example.com"));
    assert!(sent[0].contains("ben handed in a week"), "{}", sent[0]);
    assert!(sent[0].contains("Week of Jul 6, 2026"), "{}", sent[0]);
    assert!(!sent[0].contains("4000"), "{}", sent[0]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_week_already_decided_asks_nobody(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    let week_start = Day::from_ymd(2026, 7, 6).unwrap();
    let note = String::new();
    f.bens.ack(Op::SubmitWeek { week_start, note }).await;
    f.owner
        .ack(Op::DecideWeek {
            user: f.ben,
            week_start,
            approved: true,
            note: String::new(),
            minutes: None,
        })
        .await;
    let sent = f.send_later().await;
    assert_eq!(to(&sent, "ada"), Vec::<&String>::new());
    assert_eq!(to(&sent, "ben").len(), 1);
    assert!(sent[0].contains("ada approved your week"), "{}", sent[0]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_email_waits_for_what_is_wanted_and_a_new_move_is_new(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    let doing = f.doing;
    let title = Some("Two\nlines".to_owned());
    let patch = IssuePatch {
        title,
        ..IssuePatch::default()
    };
    f.owner.ack(Op::UpdateIssue { id: f.issue, patch }).await;
    f.move_to(doing).await;
    let sent = f.send_later().await;
    let mail = to(&sent, "ben")[0];
    assert!(
        mail.contains("Subject: ada moved WEB-1 to In progress: Two lines\n"),
        "{mail}"
    );
    // Still unread, and it moved again.
    let done = f.done;
    f.move_to(done).await;
    assert_eq!(f.send().await, Vec::<String>::new(), "not before its time");
    let sent = f.send_later().await;
    assert_eq!(to(&sent, "ben").len(), 1);

    // What they do not want makes nothing else go out early.
    let no_tasks = EmailChoices {
        tasks: false,
        ..ALL
    };
    assert_eq!(f.choose(f.ben, no_tasks).await, 204);
    f.owner.ack(comment(f.issue, "Unwanted")).await;
    f.exec("UPDATE notifications SET mail_at = now() WHERE mail_at IS NOT NULL")
        .await;
    f.owner.ack(Op::OpenDirect { user: f.ben }).await;
    let direct = direct_channel(f.ada, f.ben);
    f.owner
        .ack(Op::PostMessage {
            id: MessageId::from_uuid(Uuid::now_v7()),
            channel: direct,
            thread: None,
            text: "Just now".into(),
            mentions: Vec::new(),
            files: Vec::new(),
            card: None,
            share: None,
            reply_to: None,
            quiet: false,
            shout: None,
        })
        .await;
    assert_eq!(to(&f.send().await, "ben"), Vec::<&String>::new());
    assert_eq!(to(&f.send_later().await, "ben").len(), 1);

    // Nor is anybody told about a project that was archived.
    assert_eq!(f.choose(f.ben, ALL).await, 204);
    f.owner.ack(comment(f.issue, "The end")).await;
    f.exec("UPDATE projects SET archived_at = now()").await;
    assert_eq!(f.send_later().await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_shout_is_emailed_and_what_was_seen_or_muted_is_not(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    let say = |channel, text: &str, shout| Op::PostMessage {
        id: MessageId::from_uuid(Uuid::now_v7()),
        channel,
        thread: None,
        text: text.into(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout,
    };
    let general = ChannelId::from_uuid(Uuid::now_v7());
    f.owner
        .ack(Op::CreateChannel {
            voice: false,
            id: general,
            kind: ChannelKind::Private,
            name: "launch".into(),
            topic: String::new(),
            members: vec![f.ben],
        })
        .await;
    let everyone = Some(domain::Shout::Everyone);
    f.owner.ack(say(general, "We ship", everyone)).await;
    let sent = f.send_later().await;
    assert_eq!(to(&sent, "ben").len(), 1, "{sent:?}");
    assert!(
        sent[0].contains("wrote to everyone in #launch"),
        "{}",
        sent[0]
    );
    assert!(sent[0].contains("We ship"), "{}", sent[0]);

    // Read, then marked unread: they know of it.
    f.owner.ack(Op::OpenDirect { user: f.ben }).await;
    let direct = direct_channel(f.ada, f.ben);
    let op = say(direct, "Call me", None);
    let Op::PostMessage { id, .. } = &op else {
        unreachable!()
    };
    let id = *id;
    f.owner.ack(op).await;
    f.bens
        .ack(Op::ReadChannel {
            channel: direct,
            up_to: 1,
        })
        .await;
    f.bens.ack(Op::UnreadFrom { id }).await;
    // The line about a pin is nobody's message.
    f.owner.ack(Op::PinMessage { id, on: true }).await;
    assert_eq!(f.send_later().await, Vec::<String>::new());

    // Muted after it was said, and before.
    f.owner.ack(say(general, "Again", everyone)).await;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let until = i64::try_from(now.unwrap().as_millis()).unwrap() + 3_600_000;
    for channel in [general, direct] {
        let until_ms = Some(until);
        f.bens.ack(Op::MuteChannel { channel, until_ms }).await;
        f.owner.ack(say(channel, "Once more", None)).await;
    }
    assert_eq!(f.send_later().await, Vec::<String>::new());
}

#[sqlx::test(migrations = "../../migrations")]
async fn what_came_while_a_conversation_was_silent_is_never_emailed(pool: PgPool) {
    let mut f = Box::pin(fixture(pool)).await;
    let say = |channel, text: &str| Op::PostMessage {
        id: MessageId::from_uuid(Uuid::now_v7()),
        channel,
        thread: None,
        text: text.into(),
        mentions: Vec::new(),
        files: Vec::new(),
        card: None,
        share: None,
        reply_to: None,
        quiet: false,
        shout: None,
    };
    f.owner.ack(Op::OpenDirect { user: f.ben }).await;
    let channel = direct_channel(f.ada, f.ben);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let hour = i64::try_from(now.unwrap().as_millis()).unwrap() + 3_600_000;
    let mute = |until_ms| Op::MuteChannel { channel, until_ms };
    let choose = |notify| Op::SetChannelNotify { channel, notify };

    // The mute ends before an email was due.
    f.bens.ack(mute(Some(hour))).await;
    f.owner.ack(say(channel, "While muted")).await;
    f.bens.ack(mute(None)).await;
    assert_eq!(f.send_later().await, Vec::<String>::new());

    // Or by itself, after one was.
    f.bens.ack(mute(Some(hour))).await;
    f.owner.ack(say(channel, "Muted still")).await;
    assert_eq!(f.send_later().await, Vec::<String>::new());
    f.exec("UPDATE channel_members SET muted_until = now() - interval '1 second'")
        .await;
    assert_eq!(f.send_later().await, Vec::<String>::new());

    for notify in [domain::Notify::Nothing, domain::Notify::Mentions] {
        f.bens.ack(choose(notify)).await;
        f.owner.ack(say(channel, "While silent")).await;
        f.bens.ack(choose(domain::Notify::All)).await;
        assert_eq!(f.send_later().await, Vec::<String>::new());
    }

    f.owner.ack(say(channel, "Heard again")).await;
    let sent = f.send_later().await;
    assert_eq!(to(&sent, "ben").len(), 1, "{sent:?}");
    assert!(sent[0].contains("Heard again"), "{}", sent[0]);
    for silent in ["While muted", "Muted still", "While silent"] {
        assert!(!sent[0].contains(silent), "{}", sent[0]);
    }
}
