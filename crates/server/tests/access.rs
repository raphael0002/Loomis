#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{Client, Server, issue_op, member, project_op, session, start, state_in};
use domain::{
    Day, InvitationId, IssueId, Level, MembershipStatus, Permission, PlanItem, ProjectId,
    ProjectRole, RateId, Rights, RoleId, RoleKind, Span, StatusCategory, TimeEntryId, UserId,
    Visibility, WebhookId, WorkflowStateId, WorkspaceId, WorkspaceRole,
};
use protocol::{
    Assignee, BudgetKind, InvitationState, IssuePatch, MemberRow, Op, Provider, RejectCode,
    RoleRow, Row, Secret, ServerMessage, Set, WebhookKind,
};
use server::bootstrap;
use sqlx::PgPool;
use uuid::Uuid;

/// A workspace with one person in each role, a project they are all in and one only its owner is.
struct World {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: UserId,
    roles: Vec<RoleRow>,
    client: Client,
    ours: ProjectId,
    theirs: ProjectId,
    todo: WorkflowStateId,
    task: IssueId,
    secret: IssueId,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let (workspace, owner) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
            .await
            .unwrap();
        let server = start(pool.clone()).await;
        let mut client = Client::connect(&server, workspace, &session(&pool, owner).await).await;
        let roles = roles_in(&client.hello(0).await.rows);
        let id = || Uuid::now_v7();
        let (ours, theirs) = (ProjectId::from_uuid(id()), ProjectId::from_uuid(id()));
        let (task, secret) = (IssueId::from_uuid(id()), IssueId::from_uuid(id()));
        let mut todo = None;
        for (project, key, issue) in [(theirs, "HID", secret), (ours, "WEB", task)] {
            client
                .ack(project_op(project, key, Visibility::Public))
                .await;
            let states = client
                .changes_until(
                    |c| matches!(&c.row, Row::State(s) if s.category == StatusCategory::Canceled),
                )
                .await;
            let state = state_in(&states, StatusCategory::Todo).id;
            client.ack(issue_op(issue, project, state, "Task")).await;
            todo = Some(state);
        }
        for project in [ours, theirs] {
            for kind in [BudgetKind::Hours, BudgetKind::Money] {
                client.ack(budget(project, kind)).await;
            }
        }
        client.ack(rate(owner)).await;
        Self {
            pool,
            server,
            workspace,
            owner,
            roles,
            client,
            ours,
            theirs,
            todo: todo.unwrap(),
            task,
            secret,
        }
    }

    fn role(&self, kind: RoleKind) -> RoleId {
        self.roles.iter().find(|role| role.kind == kind).unwrap().id
    }

    /// Someone with the role `kind`, in the project they are all in.
    async fn person(&mut self, name: &str, kind: RoleKind) -> UserId {
        let user = member(&self.pool, self.workspace, name, "member").await;
        let role = self.role(kind);
        self.client.ack(Op::AssignRole { user, role }).await;
        self.client
            .ack(Op::SetProjectRole {
                project: self.ours,
                user,
                role: Some(ProjectRole::Member),
            })
            .await;
        user
    }

    async fn connect(&self, user: UserId) -> (Client, Vec<Row>) {
        let token = session(&self.pool, user).await;
        let mut client = Client::connect(&self.server, self.workspace, &token).await;
        let rows = client.hello(0).await.rows;
        (client, rows)
    }

    async fn rows(&self, user: UserId) -> Vec<Row> {
        self.connect(user).await.1
    }

    async fn audit(&self) -> Vec<(String, String)> {
        let mut tx = self.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(self.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_as("SELECT kind, what FROM audit_log ORDER BY at, id")
            .fetch_all(&mut *tx)
            .await
            .unwrap()
    }
}

fn roles_in(rows: &[Row]) -> Vec<RoleRow> {
    rows.iter()
        .filter_map(|row| match row {
            Row::Role(role) => Some(role.clone()),
            _ => None,
        })
        .collect()
}

fn member_in(rows: &[Row], user: UserId) -> &MemberRow {
    rows.iter()
        .find_map(|row| match row {
            Row::Member(m) if m.user == user => Some(m),
            _ => None,
        })
        .unwrap()
}

fn budget(project: ProjectId, kind: BudgetKind) -> Op {
    Op::SetBudget {
        project,
        kind,
        amount: Some(1_000),
    }
}

fn rate(user: UserId) -> Op {
    Op::SetRate {
        id: RateId::from_uuid(Uuid::now_v7()),
        user,
        project: None,
        cost_minor: 4_000,
        bill_minor: Some(8_000),
        from: Day::from_days(20_000),
    }
}

fn invite(email: &str, role: RoleId, projects: Vec<ProjectId>) -> Op {
    Op::Invite {
        id: InvitationId::from_uuid(Uuid::now_v7()),
        email: email.into(),
        role,
        projects,
    }
}

fn give(issue: IssueId, user: UserId) -> Op {
    Op::UpdateIssue {
        id: issue,
        patch: IssuePatch {
            assignee: Some(Assignee::User(user)),
            ..IssuePatch::default()
        },
    }
}

fn rename(issue: IssueId) -> Op {
    Op::UpdateIssue {
        id: issue,
        patch: IssuePatch {
            title: Some("Renamed".into()),
            ..IssuePatch::default()
        },
    }
}

fn save(role: &RoleRow, rights: Rights) -> Op {
    Op::SaveRole {
        id: role.id,
        copy_of: None,
        name: role.name.clone(),
        description: role.description.clone(),
        rights,
        known: Some(Permission::COUNT),
    }
}

/// Requests only people who run the workspace, or see its money, may make.
fn workspace_requests(world: &World, someone: UserId) -> Vec<Op> {
    let (member, guest) = (world.role(RoleKind::Member), world.role(RoleKind::Guest));
    let role = world.roles.iter().find(|r| r.id == member).unwrap();
    let mut copy = save(role, Rights::default());
    if let Op::SaveRole {
        id, copy_of, name, ..
    } = &mut copy
    {
        *id = RoleId::from_uuid(Uuid::now_v7());
        *copy_of = Some(member);
        *name = "Mine".into();
    }
    vec![
        invite("new@acme.studio", member, Vec::new()),
        Op::InviteMember {
            user: UserId::from_uuid(Uuid::now_v7()),
            email: "old@acme.studio".into(),
            name: String::new(),
            role: WorkspaceRole::Member,
        },
        Op::AssignRole {
            user: someone,
            role: guest,
        },
        Op::SetMemberRole {
            user: someone,
            role: WorkspaceRole::Admin,
        },
        Op::SetLead {
            user: someone,
            lead: Some(world.owner),
        },
        Op::SetFinanceAccess {
            user: someone,
            on: true,
        },
        Op::ArchiveMember {
            user: someone,
            archived: true,
            reason: String::new(),
        },
        Op::SignOutMember { user: someone },
        save(role, role.rights),
        copy,
        Op::SetTimeZone { name: "UTC".into() },
        Op::RenameWorkspace {
            name: "Mine".into(),
        },
        Op::SetSecurity {
            idle_days: None,
            providers: vec![Provider::Google],
        },
        Op::SetWeekHours {
            user: someone,
            minutes: 60,
        },
        Op::SetDayOff {
            day: Day::from_days(20_800),
            name: Some("Holiday".into()),
        },
        Op::SetCurrency { code: "EUR".into() },
        rate(someone),
        budget(world.ours, BudgetKind::Hours),
        budget(world.ours, BudgetKind::Money),
        Op::PurgeIssue { id: world.task },
        Op::SetProjectRole {
            project: world.ours,
            user: someone,
            role: None,
        },
        Op::ArchiveProject {
            id: world.ours,
            archived: true,
        },
        Op::DecideWeek {
            user: someone,
            week_start: Day::from_days(20_790),
            approved: true,
            note: String::new(),
            minutes: None,
        },
    ]
}

/// Requests about a project the person is not in, though it is public.
fn outside_requests(world: &World) -> Vec<Op> {
    vec![
        rename(world.secret),
        issue_op(
            IssueId::from_uuid(Uuid::now_v7()),
            world.theirs,
            world.todo,
            "Mine",
        ),
        Op::StartTimer {
            id: TimeEntryId::from_uuid(Uuid::now_v7()),
            issue: world.secret,
            day: Day::from_days(20_800),
        },
        budget(world.theirs, BudgetKind::Hours),
    ]
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_role_is_refused_everything_its_table_does_not_allow(pool: PgPool) {
    let mut world = World::new(pool).await;
    let someone = world.person("sam", RoleKind::Member).await;
    for (name, kind) in [
        ("tess", RoleKind::TeamLead),
        ("mia", RoleKind::Member),
        ("gus", RoleKind::Guest),
    ] {
        let user = world.person(name, kind).await;
        let mut refused = workspace_requests(&world, someone);
        refused.extend(outside_requests(&world));
        if kind != RoleKind::TeamLead {
            let id = ProjectId::from_uuid(Uuid::now_v7());
            refused.push(project_op(id, "NEW", Visibility::Private));
        }
        if kind == RoleKind::Guest {
            world.client.ack(give(world.task, user)).await;
            refused.push(Op::StartTimer {
                id: TimeEntryId::from_uuid(Uuid::now_v7()),
                issue: world.task,
                day: Day::from_days(20_800),
            });
            refused.push(Op::Reschedule {
                item: PlanItem::Issue(world.task),
                to: Span {
                    start: Day::from_days(20_800),
                    end: Day::from_days(20_801),
                },
                skip_days_off: false,
            });
            let id = IssueId::from_uuid(Uuid::now_v7());
            refused.push(issue_op(id, world.ours, world.todo, "Mine"));
        }
        let (mut client, _) = world.connect(user).await;
        for op in refused {
            let reply = client.mutate(op.clone()).await;
            let refused = matches!(
                reply,
                ServerMessage::Reject {
                    code: RejectCode::Forbidden | RejectCode::NotFound,
                    ..
                }
            );
            assert!(refused, "{kind:?} got {reply:?} for {op:?}");
        }
        client.ack(rename(world.task)).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_cannot_touch_owners_or_give_what_they_lack(pool: PgPool) {
    let mut world = World::new(pool).await;
    let admin = world.person("alan", RoleKind::Admin).await;
    let someone = world.person("sam", RoleKind::Member).await;
    let (owner, owner_role) = (world.owner, world.role(RoleKind::Owner));
    let member = world.role(RoleKind::Member);
    let role = |kind| world.roles.iter().find(|r| r.kind == kind).unwrap();
    let billing = role(RoleKind::Member)
        .rights
        .with(Permission::ManageBilling, Level::All);
    let paid = role(RoleKind::Guest)
        .rights
        .with(Permission::SeeBudgets, Level::All);
    let refused = [
        invite("boss@acme.studio", owner_role, Vec::new()),
        Op::AssignRole {
            user: someone,
            role: owner_role,
        },
        Op::AssignRole {
            user: owner,
            role: member,
        },
        Op::AssignRole {
            user: admin,
            role: member,
        },
        Op::ArchiveMember {
            user: owner,
            archived: true,
            reason: String::new(),
        },
        Op::SignOutMember { user: owner },
        Op::SetFinanceAccess {
            user: admin,
            on: false,
        },
        save(role(RoleKind::Member), billing),
        save(role(RoleKind::Guest), paid),
        save(role(RoleKind::Owner), Rights::default()),
    ];
    let (mut client, _) = world.connect(admin).await;
    for op in refused {
        assert_eq!(
            client.reject(op.clone()).await,
            RejectCode::Forbidden,
            "{op:?}"
        );
    }
    let project = ProjectId::from_uuid(Uuid::now_v7());
    client
        .ack(project_op(project, "NEW", Visibility::Private))
        .await;
    // The last owner cannot leave the role.
    let step_down = Op::AssignRole {
        user: owner,
        role: member,
    };
    assert_eq!(world.client.reject(step_down).await, RejectCode::Forbidden);
}

/// Which private rows a snapshot holds: rates, hour budgets, money budgets, the hidden project.
fn private(rows: &[Row], hidden: ProjectId) -> [bool; 4] {
    let any = |test: &dyn Fn(&Row) -> bool| rows.iter().any(test);
    let budget = |wanted| any(&move |row: &Row| matches!(row, Row::Budget(b) if b.kind == wanted));
    [
        any(&|row| {
            matches!(
                row,
                Row::Rate(_) | Row::ProjectCost(_) | Row::ProjectProfit(_)
            )
        }),
        budget(BudgetKind::Hours),
        budget(BudgetKind::Money),
        any(&|row| match row {
            Row::Project(p) => p.id == hidden,
            Row::Issue(i) => i.project == hidden,
            Row::Budget(b) => b.project == hidden,
            Row::State(s) => s.project == hidden,
            Row::ProjectMember(m) => m.project == hidden,
            _ => false,
        }),
    ]
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_role_is_sent_only_the_rows_its_table_allows(pool: PgPool) {
    let mut world = World::new(pool).await;
    let guest = world.role(RoleKind::Guest);
    let projects = vec![world.ours];
    world
        .client
        .ack(invite("client@else.example", guest, projects))
        .await;
    for (name, kind, sees) in [
        ("alan", RoleKind::Admin, true),
        ("tess", RoleKind::TeamLead, false),
        ("mia", RoleKind::Member, false),
        ("gus", RoleKind::Guest, false),
    ] {
        let user = world.person(name, kind).await;
        let rows = world.rows(user).await;
        assert_eq!(private(&rows, world.theirs), [sees; 4], "{kind:?}");
        let invitations = rows.iter().any(|row| matches!(row, Row::Invitation(_)));
        assert_eq!(invitations, sees, "{kind:?} invitations");
        assert_eq!(roles_in(&rows).len(), 5, "{kind:?} knows the roles");
        assert_eq!(member_in(&rows, user).finance, sees, "{kind:?}");
        assert_eq!(
            member_in(&rows, world.owner).email.is_empty(),
            kind == RoleKind::Guest
        );
    }
    let user = world.person("fin", RoleKind::Member).await;
    world
        .client
        .ack(Op::SetFinanceAccess { user, on: true })
        .await;
    let rows = world.rows(user).await;
    assert_eq!(private(&rows, world.theirs), [true, true, true, false]);
    assert!(member_in(&rows, user).finance);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_custom_role_may_see_budgets_without_rates(pool: PgPool) {
    let mut world = World::new(pool).await;
    let member = world.role(RoleKind::Member);
    let id = RoleId::from_uuid(Uuid::now_v7());
    let rights = RoleKind::Member
        .rights()
        .with(Permission::SeeBudgets, Level::All)
        .with(Permission::PlanTimeline, Level::No);
    world
        .client
        .ack(Op::SaveRole {
            id,
            copy_of: Some(member),
            name: "Sales".into(),
            description: "Follows projects and budgets.".into(),
            rights,
            known: Some(Permission::COUNT),
        })
        .await;
    let user = world.person("kim", RoleKind::Member).await;
    let (mut client, before) = world.connect(user).await;
    assert_eq!(private(&before, world.theirs), [false; 4]);
    world.client.ack(Op::AssignRole { user, role: id }).await;
    let rows = snapshot(&mut client).await;
    assert_eq!(private(&rows, world.theirs), [false, true, true, false]);
    let row = member_in(&rows, user);
    assert_eq!((row.role, row.role_id), (WorkspaceRole::Member, Some(id)));
    assert!(!row.finance, "rates are missing");

    // Taking the right from the role takes it from its people at once.
    let role = roles_in(&rows).into_iter().find(|r| r.id == id).unwrap();
    world
        .client
        .ack(save(&role, RoleKind::Member.rights()))
        .await;
    let rows = snapshot(&mut client).await;
    assert_eq!(private(&rows, world.theirs), [false; 4]);
    let same = Op::SaveRole {
        id: RoleId::from_uuid(Uuid::now_v7()),
        copy_of: Some(member),
        name: "sales".into(),
        description: String::new(),
        rights,
        known: Some(Permission::COUNT),
    };
    assert_eq!(world.client.reject(same).await, RejectCode::Conflict);
    let said: Vec<String> = world.audit().await.into_iter().map(|(_, w)| w).collect();
    for entry in [
        "Created the role Sales",
        "Changed kim from Member to Sales",
        "Changed the role Sales (2 permissions)",
    ] {
        assert!(said.iter().any(|what| what == entry), "{entry}: {said:?}");
    }
}

/// The next snapshot pushed to `client` without a Hello.
async fn snapshot(client: &mut Client) -> Vec<Row> {
    let mut rows = Vec::new();
    loop {
        if let ServerMessage::Snapshot {
            rows: part, last, ..
        } = client.recv().await
        {
            rows.extend(part);
            if last {
                return rows;
            }
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_team_lead_decides_only_their_teams_weeks(pool: PgPool) {
    let mut world = World::new(pool).await;
    let lead = world.person("tess", RoleKind::TeamLead).await;
    let mine = world.person("mia", RoleKind::Member).await;
    let other = world.person("oli", RoleKind::Member).await;
    let week = Day::from_days(20_790);
    for user in [mine, other] {
        let (mut client, _) = world.connect(user).await;
        client
            .ack(Op::SubmitWeek {
                week_start: week,
                note: String::new(),
            })
            .await;
    }
    let decide = |user| Op::DecideWeek {
        user,
        week_start: week,
        approved: true,
        note: String::new(),
        minutes: None,
    };
    let weeks = |rows: &[Row]| -> Vec<UserId> {
        rows.iter()
            .filter_map(|row| match row {
                Row::WeekApproval(week) => Some(week.user),
                _ => None,
            })
            .collect()
    };
    let (mut client, rows) = world.connect(lead).await;
    assert_eq!(weeks(&rows), []);
    assert_eq!(client.reject(decide(mine)).await, RejectCode::Forbidden);

    let team = |user, lead| Op::SetLead { user, lead };
    world.client.ack(team(mine, Some(lead))).await;
    assert_eq!(weeks(&snapshot(&mut client).await), [mine]);
    client.ack(decide(mine)).await;
    assert_eq!(client.reject(decide(other)).await, RejectCode::Forbidden);

    world.client.ack(team(mine, None)).await;
    assert_eq!(weeks(&snapshot(&mut client).await), []);
    for (user, lead) in [
        (mine, mine),
        (mine, world.person("gus", RoleKind::Guest).await),
    ] {
        let code = world.client.reject(team(user, Some(lead))).await;
        assert_eq!(code, RejectCode::Forbidden);
    }
}

fn invitation_in(rows: &[Row], email: &str) -> Option<(InvitationId, InvitationState)> {
    rows.iter().find_map(|row| match row {
        Row::Invitation(i) if i.email == email => Some((i.id, i.state)),
        _ => None,
    })
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_invitation_waits_and_can_be_sent_again_or_cancelled(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (member, guest) = (world.role(RoleKind::Member), world.role(RoleKind::Guest));
    let dana = "dana@acme.studio";
    world
        .client
        .ack(invite("  Dana@Acme.Studio ", member, vec![world.ours]))
        .await;
    let rows = world.rows(world.owner).await;
    let (id, state) = invitation_in(&rows, dana).unwrap();
    assert_eq!(state, InvitationState::Waiting);
    let people = rows.iter().filter(|r| matches!(r, Row::Member(_))).count();
    assert_eq!(people, 1, "not a member until they accept");

    let again = world.client.reject(invite(dana, member, Vec::new())).await;
    assert_eq!(again, RejectCode::Conflict, "one invitation at a time");
    let known = invite("ada@acme.studio", member, Vec::new());
    assert_eq!(world.client.reject(known).await, RejectCode::Conflict);
    for bad in [
        invite("not an address", member, Vec::new()),
        invite("client@else.example", guest, Vec::new()),
    ] {
        assert_eq!(world.client.reject(bad).await, RejectCode::Invalid);
    }

    world.client.ack(Op::ResendInvitation { id }).await;
    let cancel = |cancelled| Op::CancelInvitation { id, cancelled };
    world.client.ack(cancel(true)).await;
    assert!(invitation_in(&world.rows(world.owner).await, dana).is_none());
    let resend = world.client.reject(Op::ResendInvitation { id }).await;
    assert_eq!(resend, RejectCode::Conflict, "cancelled");
    world.client.ack(cancel(false)).await;
    assert!(invitation_in(&world.rows(world.owner).await, dana).is_some());

    // One that ran out makes room for another.
    common::scoped_exec(
        &world.pool,
        world.workspace,
        "UPDATE invitations SET expires_at = now() - interval '1 day' WHERE id = $1",
        &[id.as_uuid()],
    )
    .await;
    world.client.ack(invite(dana, member, Vec::new())).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn suspending_signs_out_and_the_log_only_grows(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = world.person("mia", RoleKind::Member).await;
    let (mut one, _) = world.connect(user).await;
    let (mut two, _) = world.connect(user).await;
    world.client.ack(Op::SignOutMember { user }).await;
    assert!(one.close_code().await.is_some() && two.close_code().await.is_some());

    let token = session(&world.pool, user).await;
    let (mut three, _) = world.connect(user).await;
    let suspend = |archived| Op::ArchiveMember {
        user,
        archived,
        reason: String::new(),
    };
    world.client.ack(suspend(true)).await;
    assert!(three.close_code().await.is_some());
    let me = reqwest::Client::new()
        .get(format!("{}/auth/me", world.server.http))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), 401, "they are in no other workspace");
    let rows = world.rows(world.owner).await;
    assert_eq!(member_in(&rows, user).status, MembershipStatus::Archived);
    world.client.ack(suspend(false)).await;
    world.connect(user).await;

    let log = world.audit().await;
    for entry in [
        ("security", "Signed mia out of this workspace"),
        ("member", "Suspended mia"),
        ("member", "Restored mia"),
    ] {
        assert!(log.iter().any(|(k, w)| (k.as_str(), w.as_str()) == entry));
    }
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let changed = sqlx::query("UPDATE audit_log SET what = 'nothing'")
        .execute(&mut *tx)
        .await;
    assert!(changed.is_err(), "entries cannot be edited");
}

fn dates(id: IssueId) -> [Op; 2] {
    let day = Set::To(Day::from_days(20_500));
    let patch = |due, start| IssuePatch {
        due,
        start,
        ..IssuePatch::default()
    };
    [patch(Some(day), None), patch(None, Some(day))].map(|patch| Op::UpdateIssue { id, patch })
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_guest_edits_their_task_but_never_its_dates(pool: PgPool) {
    let mut world = World::new(pool).await;
    let task = world.task;
    for (name, kind, allowed) in [
        ("gus", RoleKind::Guest, false),
        ("mia", RoleKind::Member, true),
    ] {
        let user = world.person(name, kind).await;
        let give = IssuePatch {
            assignee: Some(Assignee::User(user)),
            ..IssuePatch::default()
        };
        world
            .client
            .ack(Op::UpdateIssue {
                id: task,
                patch: give,
            })
            .await;
        let (mut client, _) = world.connect(user).await;
        let rename = IssuePatch {
            title: Some("Mine".into()),
            ..IssuePatch::default()
        };
        client
            .ack(Op::UpdateIssue {
                id: task,
                patch: rename,
            })
            .await;
        for op in dates(task) {
            if allowed {
                client.ack(op).await;
            } else {
                assert_eq!(client.reject(op).await, RejectCode::Forbidden);
            }
        }
    }
}

/// Gives the waiting invitation of `email` the link `token`, as only its mail has the real one.
async fn relink(world: &World, email: &str, token: &str) {
    let rows = world.rows(world.owner).await;
    let (id, _) = invitation_in(&rows, email).unwrap();
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("UPDATE invitations SET token_hash = sha256($2::bytea) WHERE id = $1")
        .bind(id.as_uuid())
        .bind(token.as_bytes())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn someone_in_a_workspace_joins_another_only_from_the_mailed_page(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (_, dana) = bootstrap(&world.pool, "dana@beta.studio", "beta", "Beta")
        .await
        .unwrap();
    let member = world.role(RoleKind::Member);
    let ours = vec![world.ours];
    world
        .client
        .ack(invite("dana@beta.studio", member, ours))
        .await;
    world
        .client
        .ack(invite("new@acme.studio", member, Vec::new()))
        .await;
    relink(&world, "dana@beta.studio", "danas").await;
    relink(&world, "new@acme.studio", "news").await;

    let http = reqwest::Client::new();
    let url = |token: &str| format!("{}/auth/invite/{token}", world.server.http);
    let opened = http.get(url("danas")).send().await.unwrap();
    assert!(opened.text().await.unwrap().contains("Join Acme</button>"));
    let is_in = |rows: &[Row]| {
        rows.iter()
            .any(|r| matches!(r, Row::Member(m) if m.user == dana))
    };
    assert!(
        !is_in(&world.rows(world.owner).await),
        "opening joins nobody"
    );

    // Someone without an account signs in to join: the page only takes the address for theirs.
    let page = http.get(url("news")).send().await.unwrap();
    assert!(page.text().await.unwrap().contains("Join Acme</button>"));
    let page = http.post(url("news")).send().await.unwrap();
    assert_eq!(page.status(), 200);
    assert!(page.text().await.unwrap().contains("One step to go"));
    let news = |row: &Row| matches!(row, Row::Member(m) if m.email == "new@acme.studio");
    assert!(!world.rows(world.owner).await.iter().any(news));

    let joined = http.post(url("danas")).send().await.unwrap();
    assert_eq!(joined.status(), 200);
    assert!(joined.text().await.unwrap().contains("You are in Acme"));
    let rows = world.rows(world.owner).await;
    assert!(is_in(&rows));
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::ProjectMember(m) if m.user == dana))
    );
    let again = http.post(url("danas")).send().await.unwrap();
    assert_eq!(again.status(), 404, "once");
}

#[sqlx::test(migrations = "../../migrations")]
async fn invitations_end_with_their_senders_right_to_send_them(pool: PgPool) {
    let mut world = World::new(pool).await;
    let (admin, member) = (world.role(RoleKind::Admin), world.role(RoleKind::Member));
    for (n, end) in [true, false].into_iter().enumerate() {
        let user = world.person(&format!("al{n}"), RoleKind::Admin).await;
        let (mut client, _) = world.connect(user).await;
        let email = format!("second{n}@acme.studio");
        client.ack(invite(&email, admin, Vec::new())).await;
        assert!(invitation_in(&world.rows(world.owner).await, &email).is_some());
        let demote = Op::AssignRole { user, role: member };
        let suspend = Op::ArchiveMember {
            user,
            archived: true,
            reason: String::new(),
        };
        world.client.ack(if end { suspend } else { demote }).await;
        assert!(invitation_in(&world.rows(world.owner).await, &email).is_none());
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_api_token_works_in_its_workspace_until_signed_out(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = world.person("mia", RoleKind::Member).await;
    let (beta, _) = bootstrap(&world.pool, "bo@beta.studio", "beta", "Beta")
        .await
        .unwrap();
    let join = "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')";
    common::scoped_exec(&world.pool, beta, join, &[beta.as_uuid(), user.as_uuid()]).await;
    let add = "INSERT INTO api_tokens (id, workspace_id, user_id, name, token_hash) \
               VALUES ($1, $2, $3, 'cli', sha256('lm_mine'))";
    let ids = [Uuid::now_v7(), world.workspace.as_uuid(), user.as_uuid()];
    common::scoped_exec(&world.pool, world.workspace, add, &ids).await;
    let http = reqwest::Client::new();
    let list = async |workspace: WorkspaceId| {
        let url = format!("{}/api/v1/workspaces/{workspace}/issues", world.server.http);
        let request = http.get(url).bearer_auth("lm_mine");
        request.send().await.unwrap().status()
    };
    assert_eq!(list(world.workspace).await, 200);
    assert_eq!(
        list(beta).await,
        403,
        "a member there, but the token is not"
    );
    world.client.ack(Op::SignOutMember { user }).await;
    assert_eq!(list(world.workspace).await, 401);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_new_lead_is_sent_the_webhooks_at_once(pool: PgPool) {
    let mut world = World::new(pool).await;
    let user = world.person("mia", RoleKind::Member).await;
    let hook = Op::ConnectWebhook {
        id: WebhookId::from_uuid(Uuid::now_v7()),
        project: world.ours,
        kind: WebhookKind::Slack,
        url: "https://hooks.slack.com/services/T0/B0/x".into(),
        secret: Secret::new("0123456789abcdef".repeat(2)),
    };
    world.client.ack(hook).await;
    let (mut client, rows) = world.connect(user).await;
    let hooks = |rows: &[Row]| rows.iter().filter(|r| matches!(r, Row::Webhook(_))).count();
    assert_eq!(hooks(&rows), 0);
    let lead = Op::SetProjectRole {
        project: world.ours,
        user,
        role: Some(ProjectRole::Lead),
    };
    world.client.ack(lead).await;
    assert_eq!(hooks(&snapshot(&mut client).await), 1);
}

/// Version 0.2 sends the fifteen rights it knows, and knows nothing of the one that came after.
#[sqlx::test(migrations = "../../migrations")]
async fn an_older_app_saves_a_role_without_taking_what_it_cannot_see(pool: PgPool) {
    let mut world = World::new(pool).await;
    let of = |rows: &[Row], id| roles_in(rows).into_iter().find(|r| r.id == id).unwrap();
    let old_app = |id, copy_of, name: &str, rights: Rights| Op::SaveRole {
        id,
        copy_of,
        name: name.into(),
        description: String::new(),
        rights: rights.with(Permission::TellEveryone, Level::No),
        known: None,
    };
    let lead = world.role(RoleKind::TeamLead);
    let rights = RoleKind::TeamLead.rights();
    assert!(rights.has(Permission::TellEveryone));
    let fewer = rights.with(Permission::CreateProjects, Level::No);
    world.client.ack(old_app(lead, None, "Lead", fewer)).await;
    let copy = RoleId::from_uuid(Uuid::now_v7());
    world
        .client
        .ack(old_app(copy, Some(lead), "Captain", rights))
        .await;
    let plain = RoleId::from_uuid(Uuid::now_v7());
    let member = world.role(RoleKind::Member);
    let from_member = old_app(plain, Some(member), "Plain", RoleKind::Member.rights());
    world.client.ack(from_member).await;
    let rows = world.rows(world.owner).await;
    assert_eq!(of(&rows, lead).rights, fewer);
    assert_eq!(of(&rows, copy).rights, rights);
    assert!(!of(&rows, plain).rights.has(Permission::TellEveryone));

    // One that knows of it takes it away.
    let mut now = old_app(lead, None, "Lead", fewer);
    if let Op::SaveRole { known, .. } = &mut now {
        *known = Some(Permission::COUNT);
    }
    world.client.ack(now).await;
    let rows = world.rows(world.owner).await;
    assert!(!of(&rows, lead).rights.has(Permission::TellEveryone));
    let said: Vec<String> = world.audit().await.into_iter().map(|(_, w)| w).collect();
    let both = said
        .iter()
        .filter(|what| *what == "Changed the role Lead (1 permission)");
    assert_eq!(both.count(), 2, "{said:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_loses_a_role_loses_what_they_set_up_with_it(pool: PgPool) {
    let mut world = World::new(pool).await;
    let kim = world.person("kim", RoleKind::Admin).await;
    let (mut client, _) = world.connect(kim).await;
    let member = world.role(RoleKind::Member);
    client
        .ack(invite("friend@acme.studio", member, vec![world.ours]))
        .await;
    let hook = WebhookId::from_uuid(Uuid::now_v7());
    client
        .ack(Op::ConnectWebhook {
            id: hook,
            project: world.ours,
            kind: WebhookKind::Slack,
            url: "https://hooks.example.com/kim".into(),
            secret: Secret::new("a-webhook-secret-of-forty-three-characters!".into()),
        })
        .await;
    world
        .client
        .ack(Op::AssignRole {
            user: kim,
            role: member,
        })
        .await;
    let rows = world.rows(world.owner).await;
    let waits = rows.iter().any(|row| {
        matches!(row, Row::Invitation(i)
            if i.email == "friend@acme.studio" && i.state == InvitationState::Waiting)
    });
    assert!(!waits, "a friend still gets in by it");
    let hooked =
        (rows.iter()).any(|row| matches!(row, Row::Webhook(w) if w.id == hook && !w.archived));
    assert!(!hooked, "the project is still told to them");
}

#[sqlx::test(migrations = "../../migrations")]
async fn invitations_cannot_be_used_to_flood_anyone(pool: PgPool) {
    let mut world = World::new(pool).await;
    let member = world.role(RoleKind::Member);
    let id = InvitationId::from_uuid(Uuid::now_v7());
    let mut first = invite("dana@beta.studio", member, Vec::new());
    if let Op::Invite { id: own, .. } = &mut first {
        *own = id;
    }
    world.client.ack(first).await;
    for _ in 0..4 {
        world.client.ack(Op::ResendInvitation { id }).await;
    }
    assert_eq!(
        world.client.reject(Op::ResendInvitation { id }).await,
        RejectCode::Conflict,
        "a sixth mail to one address in a day"
    );
    common::scoped_exec(
        &world.pool,
        world.workspace,
        "INSERT INTO invitations (id, workspace_id, email, role_id, projects, invited_by, \
             token_hash, expires_at) \
         SELECT gen_random_uuid(), workspace_id, n || '@beta.studio', role_id, projects, \
             invited_by, sha256(n::text::bytea), expires_at \
         FROM invitations CROSS JOIN generate_series(1, 199) n WHERE id = $1",
        &[id.as_uuid()],
    )
    .await;
    let one_more = invite("one-more@beta.studio", member, Vec::new());
    assert_eq!(world.client.reject(one_more).await, RejectCode::Invalid);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_guest_reads_only_names_of_colleagues(pool: PgPool) {
    let mut world = World::new(pool).await;
    let kim = world.person("kim", RoleKind::Member).await;
    let guest = world.person("gus", RoleKind::Guest).await;
    let lead = Some(world.owner);
    world.client.ack(Op::SetLead { user: kim, lead }).await;
    let rows = world.rows(world.owner).await;
    assert_eq!(member_in(&rows, kim).lead, lead);
    let rows = world.rows(guest).await;
    let seen = member_in(&rows, kim);
    assert_eq!(
        (seen.lead, seen.finance, seen.invited),
        (None, false, false)
    );
    assert!(seen.title.is_empty() && seen.email.is_empty());
}
