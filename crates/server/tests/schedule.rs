#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{
    Client, Server, issue_op, member, new_ids, project_op, scoped_exec, session, start, state_in,
};
use domain::{
    Day, IssueId, Link, LinkRule, LinkedMoves, MilestoneId, PlanItem, ProjectId, ProjectRole,
    SortKey, Span, StatusCategory, Visibility, WorkflowStateId, WorkspaceId,
};
use protocol::{
    CalendarRow, IssuePatch, IssueRow, LinkState, MilestoneRow, Op, PlanDates, ProjectPatch,
    RejectCode, Row, ServerMessage, Set,
};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

struct Plan {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: Client,
    project: ProjectId,
    todo: WorkflowStateId,
    done: WorkflowStateId,
}

fn dec(day: u32) -> Day {
    Day::from_ymd(2026, 12, day).unwrap()
}

const fn span(start: Day, end: Day) -> Span {
    Span { start, end }
}

const fn task(id: IssueId) -> PlanItem {
    PlanItem::Issue(id)
}

fn moving(item: PlanItem, to: Span) -> Op {
    Op::Reschedule {
        item,
        to,
        skip_days_off: true,
    }
}

fn linking(before: PlanItem, after: PlanItem, rule: LinkRule, gap: i16) -> Op {
    Op::LinkTasks {
        link: Link {
            before,
            after,
            rule,
            gap,
        },
        skip_days_off: true,
    }
}

async fn plan(pool: PgPool) -> Plan {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = start(pool.clone()).await;
    let token = session(&pool, ada).await;
    let mut owner = Client::connect(&server, workspace, &token).await;
    owner.hello(0).await;
    let (project, _) = new_ids();
    owner
        .ack(project_op(project, "WEB", Visibility::Public))
        .await;
    let states = owner
        .changes_until(
            |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
        )
        .await;
    Plan {
        pool,
        server,
        workspace,
        owner,
        project,
        todo: state_in(&states, StatusCategory::Todo).id,
        done: state_in(&states, StatusCategory::Done).id,
    }
}

impl Plan {
    async fn task(&mut self, title: &str, dates: Span) -> IssueId {
        let id = IssueId::from_uuid(Uuid::now_v7());
        self.owner
            .ack(issue_op(id, self.project, self.todo, title))
            .await;
        self.owner
            .ack(Op::UpdateIssue {
                id,
                patch: IssuePatch {
                    start: Some(Set::To(dates.start)),
                    due: Some(Set::To(dates.end)),
                    ..IssuePatch::default()
                },
            })
            .await;
        id
    }

    async fn milestone(&mut self, target: Day) -> MilestoneId {
        let id = MilestoneId::from_uuid(Uuid::now_v7());
        self.owner
            .ack(Op::CreateMilestone {
                id,
                project: self.project,
                name: "Beta".into(),
                target: Some(target),
                sort_key: SortKey::spread(1).unwrap().pop().unwrap(),
                description: String::new(),
                kind: domain::MilestoneKind::Goal,
            })
            .await;
        id
    }

    async fn person(&mut self, name: &str, role: &str, in_project: ProjectRole) -> Client {
        let user = member(&self.pool, self.workspace, name, role).await;
        self.owner
            .ack(Op::SetProjectRole {
                project: self.project,
                user,
                role: Some(in_project),
            })
            .await;
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        client.hello(0).await;
        client
    }

    /// What a new device of the owner would load.
    async fn stored(&self) -> Vec<Row> {
        let owner = sqlx::query_scalar::<_, Uuid>("SELECT id FROM users WHERE email = $1")
            .bind("ada@example.com")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let token = session(&self.pool, domain::UserId::from_uuid(owner)).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        client.hello(0).await.rows
    }
}

fn issue(rows: &[Row], id: IssueId) -> IssueRow {
    rows.iter()
        .find_map(|row| match row {
            Row::Issue(issue) if issue.id == id => Some(issue.clone()),
            _ => None,
        })
        .unwrap()
}

fn dates(rows: &[Row], id: IssueId) -> (Option<Day>, Option<Day>) {
    let issue = issue(rows, id);
    (issue.start, issue.due)
}

fn milestone(rows: &[Row], id: MilestoneId) -> MilestoneRow {
    rows.iter()
        .find_map(|row| match row {
            Row::Milestone(milestone) if milestone.id == id => Some(milestone.clone()),
            _ => None,
        })
        .unwrap()
}

fn links(rows: &[Row]) -> Vec<LinkState> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Dependency(edge) => Some(LinkState {
                link: edge.link(),
                removed: edge.removed,
            }),
            Row::MilestoneLink(row) => Some(LinkState {
                link: row.link,
                removed: row.removed,
            }),
            _ => None,
        })
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_move_carries_linked_work_past_weekends_and_days_off(pool: PgPool) {
    let mut p = plan(pool).await;
    let build = p.task("Build", span(dec(14), dec(16))).await;
    let check = p.task("Check", span(dec(17), dec(18))).await;
    let beta = p.milestone(dec(18)).await;
    let finish_start = LinkRule::FinishStart;
    p.owner
        .ack(linking(task(build), task(check), finish_start, 0))
        .await;
    p.owner
        .ack(linking(
            task(check),
            PlanItem::Milestone(beta),
            finish_start,
            0,
        ))
        .await;
    p.owner
        .ack(Op::SetDayOff {
            day: dec(25),
            name: Some(" Christmas ".into()),
        })
        .await;
    // Three working days later: check can only start on Christmas Eve, skips the 25th and the
    // weekend, and the milestone follows it.
    p.owner
        .ack(moving(task(build), span(dec(17), dec(23))))
        .await;
    let rows = p.stored().await;
    assert_eq!(dates(&rows, build), (Some(dec(17)), Some(dec(23))));
    assert_eq!(dates(&rows, check), (Some(dec(24)), Some(dec(28))));
    assert_eq!(milestone(&rows, beta).target, Some(dec(28)));
    let check = issue(&rows, check);
    assert_eq!(
        (check.first_start, check.first_due),
        (Some(dec(17)), Some(dec(18))),
        "the original plan is kept"
    );
    assert!(rows.iter().any(
        |row| matches!(row, Row::Calendar(CalendarRow { days_off, .. })
        if days_off.len() == 1 && days_off[0].name == "Christmas")
    ));
}

#[sqlx::test(migrations = "../../migrations")]
async fn locked_and_finished_work_stays_and_a_project_can_leave_links_alone(pool: PgPool) {
    let mut p = plan(pool).await;
    let first = p.task("First", span(dec(14), dec(15))).await;
    let locked = p.task("Locked", span(dec(16), dec(17))).await;
    let finished = p.task("Finished", span(dec(16), dec(17))).await;
    let open = p.task("Open", span(dec(16), dec(17))).await;
    for after in [locked, finished, open] {
        p.owner
            .ack(linking(task(first), task(after), LinkRule::FinishStart, 0))
            .await;
    }
    p.owner
        .ack(Op::LockDates {
            item: task(locked),
            locked: true,
        })
        .await;
    p.owner
        .ack(Op::MoveIssue {
            id: finished,
            state: p.done,
            sort_key: SortKey::spread(1).unwrap().pop().unwrap(),
        })
        .await;
    p.owner
        .ack(moving(task(first), span(dec(16), dec(17))))
        .await;
    let was = (Some(dec(16)), Some(dec(17)));
    let rows = p.stored().await;
    assert!(issue(&rows, locked).dates_locked);
    assert_eq!(dates(&rows, locked), was);
    assert_eq!(dates(&rows, finished), was);
    assert_eq!(dates(&rows, open), (Some(dec(18)), Some(dec(21))));

    p.owner
        .ack(Op::UpdateProject {
            id: p.project,
            patch: ProjectPatch {
                linked_moves: Some(LinkedMoves::Leave),
                ..ProjectPatch::default()
            },
        })
        .await;
    p.owner
        .ack(moving(task(first), span(dec(21), dec(22))))
        .await;
    let rows = p.stored().await;
    assert_eq!(dates(&rows, open), (Some(dec(18)), Some(dec(21))));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_loop_is_refused_even_through_a_milestone(pool: PgPool) {
    let mut p = plan(pool).await;
    let first = p.task("First", span(dec(14), dec(15))).await;
    let second = p.task("Second", span(dec(21), dec(22))).await;
    let beta = PlanItem::Milestone(p.milestone(dec(16)).await);
    let gamma = PlanItem::Milestone(p.milestone(dec(17)).await);
    let link = |a, b| linking(a, b, LinkRule::FinishStart, 0);
    p.owner.ack(link(task(first), beta)).await;
    p.owner.ack(link(beta, task(second))).await;
    let conflict = RejectCode::Conflict;
    assert_eq!(
        p.owner.reject(link(task(second), task(first))).await,
        conflict
    );
    assert_eq!(
        p.owner
            .reject(Op::AddDependency {
                blocker: second,
                blocked: first
            })
            .await,
        conflict,
        "an older app cannot close one either"
    );
    assert_eq!(p.owner.reject(link(beta, task(first))).await, conflict);
    let invalid = RejectCode::Invalid;
    assert_eq!(p.owner.reject(link(beta, gamma)).await, invalid);
    assert_eq!(p.owner.reject(link(beta, beta)).await, invalid);
    for gap in [-11, 31] {
        let wide = linking(task(first), task(second), LinkRule::FinishStart, gap);
        assert_eq!(p.owner.reject(wide).await, invalid);
    }
    let (elsewhere, other) = new_ids();
    p.owner
        .ack(project_op(elsewhere, "APP", Visibility::Public))
        .await;
    let states = p
        .owner
        .changes_until(|c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled && s.project == elsewhere))
        .await;
    let states: Vec<_> = states
        .into_iter()
        .filter(|c| matches!(&c.row, Row::State(s) if s.project == elsewhere))
        .collect();
    let todo = state_in(&states, StatusCategory::Todo).id;
    p.owner.ack(issue_op(other, elsewhere, todo, "Other")).await;
    assert_eq!(
        p.owner.reject(link(task(first), task(other))).await,
        invalid
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_people_linking_at_once_never_make_a_loop(pool: PgPool) {
    let mut p = plan(pool).await;
    let mut dana = p.person("dana", "member", ProjectRole::Member).await;
    for round in 0..10 {
        let first = p.task("First", span(dec(14), dec(15))).await;
        let second = p.task("Second", span(dec(14), dec(15))).await;
        let there = linking(task(first), task(second), LinkRule::FinishStart, 0);
        let back = linking(task(second), task(first), LinkRule::FinishStart, 0);
        let (mine, theirs) = tokio::join!(p.owner.mutate(there), dana.mutate(back));
        let acks = [&mine, &theirs]
            .iter()
            .filter(|answer| matches!(answer, ServerMessage::Ack { .. }))
            .count();
        assert_eq!(acks, 1, "round {round}: {mine:?} {theirs:?}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn guests_never_plan_and_only_admins_set_the_calendar(pool: PgPool) {
    let mut p = plan(pool).await;
    let first = p.task("First", span(dec(14), dec(15))).await;
    let second = p.task("Second", span(dec(16), dec(17))).await;
    let beta = PlanItem::Milestone(p.milestone(dec(18)).await);
    let mut guest = p.person("gil", "guest", ProjectRole::Member).await;
    let mut viewer = p.person("vic", "member", ProjectRole::Viewer).await;
    let mut dana = p.person("dana", "member", ProjectRole::Member).await;
    let forbidden = RejectCode::Forbidden;
    let ops = [
        moving(task(first), span(dec(15), dec(16))),
        moving(beta, span(dec(19), dec(19))),
        linking(task(first), task(second), LinkRule::FinishStart, 0),
        Op::UnlinkTasks {
            before: task(first),
            after: task(second),
        },
        Op::RestorePlan {
            dates: vec![PlanDates {
                item: task(first),
                start: None,
                due: None,
            }],
            link: None,
        },
        Op::LockDates {
            item: beta,
            locked: true,
        },
    ];
    for op in ops {
        assert_eq!(guest.reject(op.clone()).await, forbidden, "{op:?}");
        assert_eq!(viewer.reject(op.clone()).await, forbidden, "{op:?}");
    }
    let week = Op::SetWorkWeek {
        week: [true, true, true, true, false, false, false],
        day_minutes: 420,
    };
    let day_off = Op::SetDayOff {
        day: dec(24),
        name: Some("Christmas Eve".into()),
    };
    for op in [week.clone(), day_off] {
        assert_eq!(dana.reject(op).await, forbidden);
    }
    dana.ack(moving(beta, span(dec(21), dec(21)))).await;
    p.owner.ack(week).await;
    let none = Op::SetWorkWeek {
        week: [false; 7],
        day_minutes: 480,
    };
    assert_eq!(p.owner.reject(none).await, RejectCode::Invalid);
    // Everyone plans around the calendar, so everyone gets it.
    guest
        .changes_until(|c| matches!(&c.row, Row::Calendar(c) if !c.week[4] && c.day_minutes == 420))
        .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn undo_puts_dates_and_links_back_exactly(pool: PgPool) {
    let mut p = plan(pool).await;
    let first = p.task("First", span(dec(14), dec(18))).await;
    let second = p.task("Second", span(dec(16), dec(17))).await;
    let link = Link {
        before: task(first),
        after: task(second),
        rule: LinkRule::StartStart,
        gap: 3,
    };
    p.owner
        .ack(Op::LinkTasks {
            link,
            skip_days_off: true,
        })
        .await;
    let rows = p.stored().await;
    assert_eq!(dates(&rows, second), (Some(dec(17)), Some(dec(18))));
    p.owner
        .ack(Op::RestorePlan {
            dates: vec![PlanDates {
                item: task(second),
                start: Some(dec(16)),
                due: Some(dec(17)),
            }],
            link: Some(LinkState {
                link,
                removed: true,
            }),
        })
        .await;
    let rows = p.stored().await;
    assert_eq!(dates(&rows, second), (Some(dec(16)), Some(dec(17))));
    assert_eq!(
        links(&rows),
        [LinkState {
            link,
            removed: true
        }]
    );
    let gone = Op::UnlinkTasks {
        before: task(first),
        after: task(second),
    };
    assert_eq!(p.owner.reject(gone).await, RejectCode::NotFound);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_linked_task_can_be_deleted_for_good(pool: PgPool) {
    let mut p = plan(pool).await;
    let first = p.task("First", span(dec(14), dec(15))).await;
    let second = p.task("Second", span(dec(16), dec(17))).await;
    let beta = PlanItem::Milestone(p.milestone(dec(18)).await);
    p.owner
        .ack(linking(task(first), task(second), LinkRule::FinishStart, 0))
        .await;
    p.owner
        .ack(linking(task(first), beta, LinkRule::FinishStart, 0))
        .await;
    p.owner
        .ack(Op::UpdateIssue {
            id: first,
            patch: IssuePatch {
                archived: Some(true),
                ..IssuePatch::default()
            },
        })
        .await;
    p.owner.ack(Op::PurgeIssue { id: first }).await;
    assert_eq!(links(&p.stored().await), []);
}

fn back(item: PlanItem, day: u32) -> PlanDates {
    PlanDates {
        item,
        start: Some(dec(day)),
        due: Some(dec(day)),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn undo_takes_each_task_once(pool: PgPool) {
    let mut p = plan(pool).await;
    let id = p.task("One", span(dec(1), dec(1))).await;
    let dates = vec![back(task(id), 2), back(task(id), 3)];
    let again = Op::RestorePlan { dates, link: None };
    assert_eq!(p.owner.reject(again).await, RejectCode::Invalid);
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_write_does_not_send_the_whole_database_to_everyone(pool: PgPool) {
    let mut p = plan(pool).await;
    let mut dates = Vec::new();
    for n in 0..60 {
        let id = p.task(&format!("Task {n}"), span(dec(1), dec(1))).await;
        dates.push(back(task(id), 2));
    }
    // As long as a description may be, in the longest letters.
    let long = "UPDATE issues SET description_md = repeat('😀', 200000)";
    scoped_exec(&p.pool, p.workspace, long, &[]).await;
    let all = Op::RestorePlan { dates, link: None };
    assert_eq!(p.owner.reject(all).await, RejectCode::Invalid);
}
