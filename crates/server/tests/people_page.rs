//! The People page: who reads whose work, what is noted, and that its totals match elsewhere.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, start, state_in,
    with_project,
};
use domain::{
    Day, IssueId, ProjectId, ProjectRole, SortKey, StatusCategory, TimeEntryId, UserId, Visibility,
    WorkflowStateId, WorkspaceId, period_start, timesheet, week_start,
};
use protocol::{
    Assignee, ClientMessage, IssuePatch, Op, PeopleReport, PersonReport, Report, Row,
    ServerMessage, Set, WorkEventKind,
};
use reqwest::StatusCode;
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

struct World {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: UserId,
    ada: Client,
    project: ProjectId,
    todo: WorkflowStateId,
    doing: WorkflowStateId,
    done: WorkflowStateId,
    today: Day,
}

fn first_key() -> SortKey {
    SortKey::spread(1).unwrap().remove(0)
}

fn log(issue: IssueId, day: Day, minutes: u16) -> Op {
    Op::LogTime {
        id: TimeEntryId::from_uuid(Uuid::now_v7()),
        issue,
        day,
        minutes,
        note: "private words".into(),
        billable: true,
        started_ms: None,
    }
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let (workspace, owner) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
            .await
            .unwrap();
        let server = start(pool.clone()).await;
        let (ada, project, states) = with_project(&server, &pool, workspace, owner).await;
        let today = Day::from_days(
            sqlx::query_scalar::<_, i32>(
                "SELECT (now() AT TIME ZONE 'UTC')::date - DATE '1970-01-01'",
            )
            .fetch_one(&pool)
            .await
            .unwrap(),
        );
        Self {
            todo: state_in(&states, StatusCategory::Todo).id,
            doing: state_in(&states, StatusCategory::InProgress).id,
            done: state_in(&states, StatusCategory::Done).id,
            pool,
            server,
            workspace,
            owner,
            ada,
            project,
            today,
        }
    }

    /// A member who works in the project.
    async fn worker(&mut self, name: &str) -> UserId {
        let user = member(&self.pool, self.workspace, name, "member").await;
        self.ada
            .ack(Op::SetProjectRole {
                project: self.project,
                user,
                role: Some(ProjectRole::Member),
            })
            .await;
        user
    }

    async fn lead_of(&self, name: &str, people: &[UserId]) -> UserId {
        let lead = member(&self.pool, self.workspace, name, "member").await;
        let sql = "UPDATE memberships SET role_id = \
                   (SELECT id FROM roles WHERE kind = 'team_lead') WHERE user_id = $1";
        scoped_exec(&self.pool, self.workspace, sql, &[lead.as_uuid()]).await;
        for person in people {
            let sql = "UPDATE memberships SET lead_id = $1 WHERE user_id = $2";
            let binds = [lead.as_uuid(), person.as_uuid()];
            scoped_exec(&self.pool, self.workspace, sql, &binds).await;
        }
        lead
    }

    async fn client(&self, user: UserId) -> (Client, Vec<Row>) {
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        let rows = client.hello(0).await.rows;
        (client, rows)
    }

    async fn get(&self, viewer: UserId, path: &str) -> reqwest::Response {
        let url = format!(
            "{}/workspaces/{}/people{path}",
            self.server.http, self.workspace
        );
        let token = session(&self.pool, viewer).await;
        let request = reqwest::Client::new().get(url).bearer_auth(token);
        request.send().await.unwrap()
    }

    async fn everyone(&self, viewer: UserId) -> PeopleReport {
        let response = self.get(viewer, "?weeks=4").await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }

    async fn page(&self, viewer: UserId, person: UserId) -> PersonReport {
        let response = self.get(viewer, &format!("/{person}?weeks=4")).await;
        assert_eq!(response.status(), StatusCode::OK);
        response.json().await.unwrap()
    }

    async fn status(&self, viewer: UserId, path: &str) -> StatusCode {
        self.get(viewer, path).await.status()
    }

    /// Who opened what, oldest first.
    async fn noted(&self) -> Vec<(Uuid, String)> {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_as("SELECT actor_id, what FROM audit_log WHERE kind = 'private' ORDER BY at")
            .fetch_all(&mut *tx)
            .await
            .unwrap()
    }

    /// A task given to `person`.
    async fn task(&mut self, person: UserId, patch: IssuePatch) -> IssueId {
        let id = new_ids().1;
        self.ada
            .ack(issue_op(id, self.project, self.todo, "Login"))
            .await;
        let patch = IssuePatch {
            assignee: Some(Assignee::User(person)),
            ..patch
        };
        self.ada.ack(Op::UpdateIssue { id, patch }).await;
        id
    }

    async fn put(&mut self, id: IssueId, state: WorkflowStateId) {
        let sort_key = first_key();
        let op = Op::MoveIssue {
            id,
            state,
            sort_key,
        };
        self.ada.ack(op).await;
    }

    async fn reports(&mut self) -> Report {
        let ask = ClientMessage::LoadInsights { project: None };
        self.ada.send(Uuid::now_v7(), ask).await;
        loop {
            if let ServerMessage::Insights { report, .. } = self.ada.recv().await {
                return *report.unwrap();
            }
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_role_opens_only_the_people_it_may_and_each_opening_is_noted(pool: PgPool) {
    let world = World::new(pool).await;
    let ben = member(&world.pool, world.workspace, "ben", "member").await;
    let cy = member(&world.pool, world.workspace, "cy", "member").await;
    let admin = member(&world.pool, world.workspace, "adi", "admin").await;
    let guest = member(&world.pool, world.workspace, "gus", "guest").await;
    let lead = world.lead_of("lea", &[ben]).await;
    let everyone = [world.owner, admin, lead, ben, cy];

    let opens = |viewer: UserId, person: UserId| {
        viewer == person
            || viewer == world.owner
            || viewer == admin
            || (viewer == lead && person == ben)
    };
    let mut noted = 0;
    for viewer in everyone {
        for person in everyone {
            let status = world.status(viewer, &format!("/{person}?weeks=4")).await;
            let expected = if opens(viewer, person) {
                noted += usize::from(viewer != person);
                StatusCode::OK
            } else {
                StatusCode::FORBIDDEN
            };
            assert_eq!(status, expected, "{viewer} opening {person}");
            assert_eq!(
                world.noted().await.len(),
                noted,
                "{viewer} opening {person}"
            );
        }
        let seen = world.everyone(viewer).await;
        let listed: Vec<UserId> = (seen.people.iter().map(|p| p.user))
            .chain(seen.quiet)
            .collect();
        let expected = everyone.iter().filter(|person| opens(viewer, **person));
        assert_eq!(listed.len(), expected.count(), "{viewer}");
        assert!(listed.iter().all(|person| opens(viewer, *person)));
        noted += usize::from(listed != [viewer]);
        assert_eq!(world.noted().await.len(), noted, "{viewer}");
    }

    for path in [
        String::from("?weeks=4"),
        String::from("/export?weeks=4"),
        format!("/{guest}?weeks=4"),
        format!("/{ben}?weeks=4"),
    ] {
        assert_eq!(world.status(guest, &path).await, StatusCode::FORBIDDEN);
    }
    let guests_page = format!("/{guest}?weeks=4");
    let status = world.status(world.owner, &guests_page).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a guest has no page");
    assert_eq!(
        world.noted().await.len(),
        noted,
        "nothing opened, nothing noted"
    );
    let odd = world.status(world.owner, "?weeks=5").await;
    assert!(
        odd.is_client_error() && odd != StatusCode::FORBIDDEN,
        "{odd}"
    );
    let entry = (
        lead.as_uuid(),
        "Opened ben's page (ben@example.com)".to_owned(),
    );
    assert!(world.noted().await.contains(&entry));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_person_reads_the_same_numbers_about_themselves_as_their_lead(pool: PgPool) {
    let mut world = World::new(pool).await;
    let ben = world.worker("ben").await;
    let lead = world.lead_of("lea", &[ben]).await;
    let role = Op::SetProjectRole {
        project: world.project,
        user: lead,
        role: Some(ProjectRole::Member),
    };
    world.ada.ack(role).await;
    let issue = world.task(ben, IssuePatch::default()).await;
    let (mut client, _) = world.client(ben).await;
    client.ack(log(issue, world.today, 90)).await;
    let own = world.page(ben, ben).await;
    assert_eq!(own.work.minutes(), 90);
    assert_eq!(world.page(lead, ben).await, own);
    assert_eq!(world.page(world.owner, ben).await, own);
}

#[sqlx::test(migrations = "../../migrations")]
async fn totals_match_reports_and_the_timesheet(pool: PgPool) {
    let mut world = World::new(pool).await;
    let ben = world.worker("ben").await;
    let issue = world.task(ben, IssuePatch::default()).await;
    let (mut client, _) = world.client(ben).await;
    let from = period_start(world.today, 4);
    for (day, minutes) in [
        (from.plus(-1), 11),
        (from, 60),
        (from.plus(9), 45),
        (world.today.plus(-1), 125),
        (world.today, 30),
    ] {
        client.ack(log(issue, day, minutes)).await;
        world.ada.ack(log(issue, day, 7)).await;
    }
    let taken_back = TimeEntryId::from_uuid(Uuid::now_v7());
    client
        .ack(Op::LogTime {
            id: taken_back,
            issue,
            day: world.today,
            minutes: 400,
            note: String::new(),
            billable: false,
            started_ms: None,
        })
        .await;
    client
        .ack(Op::UpdateTimeEntry {
            id: taken_back,
            billable: None,
            minutes: None,
            archived: Some(true),
            note: None,
            day: None,
            started_ms: None,
        })
        .await;
    world.put(issue, world.done).await;

    let page = world.page(ben, ben).await;
    assert_eq!(page.work.weeks, [60, 45, 0, 155]);
    assert_eq!(page.trend, [0, 0, 0, 11, 60, 45, 0, 155]);
    assert_eq!(page.projects, [(Some(world.project), 260)]);
    let on_tasks: u32 = page.tasks.iter().map(|task| task.minutes).sum();
    assert_eq!(on_tasks, page.work.minutes());

    let rows = world.client(ben).await.1;
    let entries: Vec<((), Day, u16, bool)> = rows
        .iter()
        .filter_map(|row| match row {
            Row::TimeEntry(entry) if entry.day >= from => {
                Some(((), entry.day, entry.minutes, entry.billable))
            }
            _ => None,
        })
        .collect();
    let sheets: u32 = (0..5)
        .flat_map(|week| timesheet(&entries, week_start(from).plus(7 * week)))
        .map(|row| row.total)
        .sum();
    assert_eq!(sheets, page.work.minutes(), "the timesheet");

    let everyone = world.everyone(world.owner).await;
    let logged: u32 = everyone
        .people
        .iter()
        .map(protocol::PersonWork::minutes)
        .sum();
    let finished: u32 = everyone.people.iter().map(|p| p.done.finished).sum();
    let reports = world.reports().await;
    let up_to = |last: Day| {
        let daily = reports.hours.daily.iter();
        daily
            .take_while(|(day, _)| *day <= last)
            .last()
            .map_or(0, |(_, sum)| *sum)
    };
    assert_eq!(
        i64::from(logged),
        up_to(world.today) - up_to(from.plus(-1)),
        "Reports"
    );
    let throughput = reports.throughput.iter().rev().take(4).sum::<u32>();
    assert_eq!((finished, throughput), (1, 1));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_project_the_viewer_cannot_see_stays_unnamed_but_its_time_counts(pool: PgPool) {
    let mut world = World::new(pool).await;
    let ben = world.worker("ben").await;
    let lead = world.lead_of("lea", &[ben]).await;
    let (hidden, secret) = new_ids();
    let op = project_op(hidden, "SEC", Visibility::Private);
    world.ada.ack(op).await;
    let sql = "INSERT INTO issues (id, workspace_id, project_id, number, title, state_id, \
                   sort_key, assignee_id, creator_id) \
               SELECT $1, workspace_id, $2, 999, 'Secret merger', id, 'a0', $3, $3 \
               FROM workflow_states WHERE project_id = $2 AND category = 'in_progress' LIMIT 1";
    let binds = [secret.as_uuid(), hidden.as_uuid(), ben.as_uuid()];
    scoped_exec(&world.pool, world.workspace, sql, &binds).await;
    let role = Op::SetProjectRole {
        project: hidden,
        user: ben,
        role: Some(ProjectRole::Member),
    };
    world.ada.ack(role).await;
    let (mut client, _) = world.client(ben).await;
    client.ack(log(secret, world.today, 50)).await;

    let own = world.page(ben, ben).await;
    assert_eq!(own.projects, [(Some(hidden), 50)]);
    assert_eq!((own.tasks.len(), own.log.len()), (1, 1));

    let response = world.get(lead, &format!("/{ben}?weeks=4")).await;
    let text = response.text().await.unwrap();
    for word in [
        "Secret",
        &hidden.to_string(),
        &secret.to_string(),
        "private words",
    ] {
        assert!(!text.contains(word), "{word}");
    }
    let seen: PersonReport = serde_json::from_str(&text).unwrap();
    assert_eq!(seen.work, own.work, "the same numbers");
    assert_eq!(seen.projects, [(None, 50)]);
    assert_eq!(
        (seen.tasks.len(), seen.more_tasks, seen.log.len()),
        (0, 1, 0)
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn finished_reopened_and_planned_work_come_from_the_tasks(pool: PgPool) {
    let mut world = World::new(pool).await;
    let ben = world.worker("ben").await;
    let due = |day| IssuePatch {
        due: Some(Set::To(day)),
        estimate: Some(Set::To(2)),
        ..IssuePatch::default()
    };
    let (mut client, _) = world.client(ben).await;
    let today = world.today;
    // Five finished tasks of two points and an hour each: a point takes half an hour.
    for late in [false, false, false, false, true] {
        let id = world.task(ben, due(today.plus(-i32::from(late)))).await;
        client.ack(log(id, today, 60)).await;
        world.put(id, world.doing).await;
        world.put(id, world.done).await;
    }
    let back = world.task(ben, due(today.plus(13))).await;
    let op = |state| Op::MoveIssue {
        id: back,
        state,
        sort_key: first_key(),
    };
    client.ack(op(world.done)).await;
    client.ack(op(world.doing)).await;
    world.task(ben, IssuePatch::default()).await;

    let page = world.page(ben, ben).await;
    let done = page.work.done;
    assert_eq!((done.finished, done.dated, done.on_time), (5, 5, 4));
    assert_eq!(done.hours, Some(0));
    assert_eq!((page.work.reopened, page.work.reopened_of), (1, 6));
    assert_eq!((page.work.doing, page.work.unplanned), (1, 1));
    assert_eq!(page.work.plan.len(), 10);
    let planned: u32 = page.work.plan.iter().filter_map(|day| day.minutes).sum();
    assert_eq!(
        planned, 60,
        "two points at half an hour, all within two weeks"
    );
    let kinds: Vec<WorkEventKind> = page.log.iter().map(|event| event.kind).collect();
    assert_eq!(
        kinds[..2],
        [WorkEventKind::Reopened, WorkEventKind::Finished]
    );
    assert_eq!(kinds[2..], [WorkEventKind::Logged; 5]);
    assert_eq!(page.usual.hours, None, "one person is no team");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_archived_project_leaves_every_count_but_the_time(pool: PgPool) {
    let mut world = World::new(pool).await;
    let ben = world.worker("ben").await;
    let (mut client, _) = world.client(ben).await;
    let finished = world.task(ben, IssuePatch::default()).await;
    client.ack(log(finished, world.today, 60)).await;
    world.put(finished, world.done).await;
    let back = world.task(ben, IssuePatch::default()).await;
    world.put(back, world.done).await;
    world.put(back, world.doing).await;
    let work = world.page(ben, ben).await.work;
    assert_eq!((work.done.finished, work.reopened, work.doing), (1, 1, 1));

    let project = world.project;
    let op = Op::ArchiveProject {
        id: project,
        archived: true,
    };
    world.ada.ack(op).await;
    let page = world.page(ben, ben).await;
    let work = page.work;
    assert_eq!((work.done.finished, work.reopened, work.doing), (0, 0, 0));
    assert_eq!(work.minutes(), 60, "as the timesheet has it");
    assert_eq!(page.tasks.len(), 1, "the one with time on it");
}

/// Someone who only has work ahead is no quiet person, and the usual range tells nothing about
/// people the reader may not open.
#[sqlx::test(migrations = "../../migrations")]
async fn work_ahead_shows_and_hidden_people_stay_hidden(pool: PgPool) {
    let mut world = World::new(pool).await;
    let ben = world.worker("ben").await;
    let lead = world.lead_of("lea", &[ben]).await;
    let ahead = IssuePatch {
        due: Some(Set::To(world.today.plus(3))),
        ..IssuePatch::default()
    };
    world.task(ben, ahead).await;
    let seen = world.everyone(world.owner).await;
    assert!(seen.people.iter().any(|person| person.user == ben));
    assert!(!seen.quiet.contains(&ben));

    for name in ["cy", "dee", "eli", "fay"] {
        let person = world.worker(name).await;
        let issue = world.task(person, IssuePatch::default()).await;
        let (mut client, _) = world.client(person).await;
        client.ack(log(issue, world.today, 60)).await;
    }
    let issue = world.task(ben, IssuePatch::default()).await;
    let (mut client, _) = world.client(ben).await;
    client.ack(log(issue, world.today, 60)).await;
    assert!(world.everyone(world.owner).await.usual.hours.is_some());
    // Four hidden people could be told apart by the lead's own.
    assert_eq!(world.everyone(lead).await.usual.hours, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn no_answer_or_export_tells_of_money(pool: PgPool) {
    let mut world = World::new(pool).await;
    let issue = world.task(world.owner, IssuePatch::default()).await;
    world
        .ada
        .ack(Op::SetRate {
            id: domain::RateId::from_uuid(Uuid::now_v7()),
            user: world.owner,
            project: None,
            cost_minor: 987_654,
            bill_minor: Some(876_543),
            from: Day::from_days(20_000),
        })
        .await;
    world.ada.ack(log(issue, world.today, 60)).await;
    member(&world.pool, world.workspace, "ben", "member").await;
    let own = format!("/{}?weeks=4", world.owner);
    for path in ["?weeks=4", "/export?weeks=4", &own] {
        let text = world.get(world.owner, path).await.text().await.unwrap();
        for word in ["987654", "876543", "cost", "rate", "revenue", "currency"] {
            assert!(!text.contains(word), "{path} tells of {word}: {text}");
        }
    }
    let csv = world.get(world.owner, "/export?weeks=8").await;
    let csv = csv.text().await.unwrap();
    assert_eq!(csv.lines().count(), 2, "{csv}");
    let what: Vec<String> = world.noted().await.into_iter().map(|n| n.1).collect();
    assert_eq!(
        what,
        ["Opened People", "Exported People", "Exported People"]
    );
}
