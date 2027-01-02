//! Multi-client sync simulator (TESTING §5). Every client is a real `Engine` with its own SQLite
//! cache behind a fault-injecting proxy. Faults include writing through an outage and restarting
//! mid-outage, and a change log too old to resume from. Roles, project access and finance access
//! change along the way. After random ops and faults, every client must equal what
//! a fresh client for the same user receives, and PostgreSQL filtered by `domain::can` for that user.
//!
//! Knobs: `SIM_CLIENTS` (8), `SIM_OPS` per client (100), `SIM_SEEDS` (4), `SIM_PARALLEL` seeds at
//! once (16); `SIM_SEED=n` reruns one.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::print_stderr,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]

mod common;

use std::{collections::HashSet, net::SocketAddr, time::Duration};

use client::{Connection, Engine, Model};
use common::{Proxy, TempCache, WAIT, engine, member, session};
use domain::{
    Action, Actor, Day, IssueId, IssueType, MembershipStatus, Priority, ProjectId, ProjectRole,
    RateId, RoleKind, SortKey, Target, UserId, Visibility, WorkspaceId, WorkspaceRole, can,
};
use futures_util::{StreamExt, stream};
use protocol::{Assignee, BudgetKind, IssuePatch, Op};
use server::{DbError, bootstrap};
use sqlx::{PgPool, postgres::PgPoolOptions};
use uuid::Uuid;

/// Two simulated computers that age the log at once would lock each other out.
static AGING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// splitmix64: a seeded stream is all the simulator needs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.below(items.len())])
    }
}

fn knob(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Everything a user can read, in a stable order.
fn visible(model: &Model) -> Vec<String> {
    let mut rows: Vec<String> = model
        .projects()
        .map(|p| format!("{p:?}"))
        .chain(model.states().map(|s| format!("{s:?}")))
        .chain(model.issues().map(|i| format!("{i:?}")))
        .chain(model.members().map(|m| format!("{m:?}")))
        .chain(model.rates().into_iter().map(|r| format!("{r:?}")))
        .collect();
    for project in model.projects().map(|p| p.id) {
        for member in model.members() {
            if let Some(role) = model.project_role(project, member.user) {
                rows.push(format!("{project} {} {role:?}", member.user));
            }
        }
        for kind in [BudgetKind::Hours, BudgetKind::Money] {
            rows.extend(model.budget(project, kind).map(|b| format!("{b:?}")));
        }
        // A new project has no cost row until something costs; everything shown reads that as 0.
        let cost = model.project_cost(project);
        let cost = cost.filter(|c| c.cost_minor != 0 || c.unrated_minutes != 0);
        rows.extend(cost.map(|c| format!("{c:?}")));
    }
    rows.sort();
    rows
}

struct SimClient {
    user: UserId,
    token: String,
    cache: TempCache,
    proxy: Proxy,
    engine: Option<Engine>,
}

impl SimClient {
    fn start(&mut self, workspace: WorkspaceId) {
        self.engine = Some(engine(
            self.proxy.addr,
            workspace,
            self.user,
            &self.token,
            &self.cache,
        ));
    }

    fn engine(&self) -> &Engine {
        self.engine.as_ref().unwrap()
    }
}

/// A random op this user might try, built from what their model shows.
fn random_op(rng: &mut Rng, model: &Model, users: &[UserId]) -> Op {
    // A project just made here has no states until the server answers: nothing goes in it yet.
    let ready: HashSet<ProjectId> = model.states().map(|s| s.project).collect();
    let projects: Vec<_> = model
        .projects()
        .filter(|p| !p.archived && ready.contains(&p.id))
        .map(|p| p.id)
        .collect();
    let issues: Vec<_> = model
        .issues()
        .map(|i| (i.id, i.project, i.state, i.sort_key.clone()))
        .collect();
    let roll = rng.below(100);
    if roll < 8 || projects.is_empty() {
        let key = format!("P{}", rng.below(40));
        let visibility = if rng.below(3) == 0 {
            Visibility::Private
        } else {
            Visibility::Public
        };
        return Op::CreateProject {
            id: ProjectId::from_uuid(Uuid::now_v7()),
            name: key.clone(),
            key,
            color: "#5E6AD2".into(),
            visibility,
            states: Vec::new(),
        };
    }
    let states_of = |project: ProjectId| -> Vec<_> {
        model
            .states()
            .filter(|s| s.project == project)
            .map(|s| s.id)
            .collect()
    };
    if roll < 35 || issues.is_empty() {
        let project = *rng.pick(&projects).unwrap();
        let Some(&state) = rng.pick(&states_of(project)) else {
            return Op::Unknown;
        };
        let assignee = rng.pick(users).copied().filter(|_| rng.below(2) == 0);
        return Op::CreateIssue {
            id: IssueId::from_uuid(Uuid::now_v7()),
            project,
            title: format!("issue {}", rng.next() % 1000),
            description_md: String::new(),
            state,
            issue_type: IssueType::Task,
            priority: Priority::Medium,
            assignee,
            sort_key: SortKey::between(None, None).unwrap(),
        };
    }
    if roll >= 95 {
        // Money: finance admins only; everyone else's are refused.
        let project = *rng.pick(&projects).unwrap();
        let amount = i64::try_from(rng.below(1_000_000)).unwrap() + 1;
        if rng.below(2) == 0 {
            let kind = [BudgetKind::Hours, BudgetKind::Money][rng.below(2)];
            return Op::SetBudget {
                project,
                kind,
                amount: Some(amount),
            };
        }
        let user = *rng.pick(users).unwrap();
        let project = (rng.below(2) == 0).then_some(project);
        let from = Day::from_days(20_000 + i32::try_from(rng.below(800)).unwrap());
        return Op::SetRate {
            id: RateId::from_uuid(Uuid::now_v7()),
            user,
            project,
            cost_minor: amount,
            bill_minor: None,
            from,
        };
    }
    if roll >= 90 {
        // Access: admins change most of it, leads their own projects; the rest is refused.
        let user = *rng.pick(users).unwrap();
        return match rng.below(4) {
            0 => Op::SetMemberRole {
                user,
                role: [
                    WorkspaceRole::Admin,
                    WorkspaceRole::Member,
                    WorkspaceRole::Guest,
                ][rng.below(3)],
            },
            1 => Op::SetFinanceAccess {
                user,
                on: rng.below(2) == 0,
            },
            _ => Op::SetProjectRole {
                project: *rng.pick(&projects).unwrap(),
                user,
                role: [
                    None,
                    Some(ProjectRole::Viewer),
                    Some(ProjectRole::Member),
                    Some(ProjectRole::Lead),
                ][rng.below(4)],
            },
        };
    }
    let (id, project, current, key) = rng.pick(&issues).unwrap().clone();
    if roll < 60 {
        let state = rng.pick(&states_of(project)).copied().unwrap_or(current);
        let sort_key = if rng.below(2) == 0 {
            SortKey::between(Some(&key), None).unwrap()
        } else {
            SortKey::between(None, Some(&key)).unwrap()
        };
        return Op::MoveIssue {
            id,
            state,
            sort_key,
        };
    }
    let mut patch = IssuePatch::default();
    match rng.below(6) {
        0 => patch.title = Some(format!("edited {}", rng.next() % 1000)),
        1 => patch.description_md = Some(format!("body {}", rng.next() % 1000)),
        2 => patch.priority = Some([Priority::Low, Priority::High, Priority::Urgent][rng.below(3)]),
        3 => patch.issue_type = Some([IssueType::Bug, IssueType::Feature][rng.below(2)]),
        4 => {
            patch.assignee = Some(match rng.pick(users) {
                Some(&user) if rng.below(3) > 0 => Assignee::User(user),
                _ => Assignee::Nobody,
            });
        }
        _ => patch.archived = Some(rng.below(3) == 0),
    }
    Op::UpdateIssue { id, patch }
}

async fn run_client(
    pool: PgPool,
    seed: u64,
    index: usize,
    mut client: SimClient,
    workspace: WorkspaceId,
    users: Vec<UserId>,
    ops: u64,
) -> (SimClient, Vec<String>) {
    let mut rng = Rng(seed.wrapping_mul(1_000).wrapping_add(index as u64));
    let mut log = Vec::new();
    for step in 0..ops {
        let roll = rng.below(100);
        if roll < 4 {
            client.proxy.cut();
            log.push(format!("c{index} #{step} cut"));
        } else if roll < 6 {
            client.proxy.refuse(true);
            client.proxy.cut();
            tokio::time::sleep(Duration::from_millis(rng.next() % 300)).await;
            client.proxy.refuse(false);
            log.push(format!("c{index} #{step} outage"));
        } else if roll < 8 {
            client.proxy.swallow(true);
            let op = random_op(&mut rng, &client.engine().model(), &users);
            let sent = client.engine().mutate(op.clone());
            tokio::time::sleep(Duration::from_millis(20)).await;
            client.proxy.swallow(false);
            client.proxy.cut();
            log.push(format!("c{index} #{step} lost-then-cut {op:?} -> {sent:?}"));
        } else if roll < 10 {
            client.engine = None;
            client.start(workspace);
            log.push(format!("c{index} #{step} restart"));
        } else if roll < 11 {
            client.engine = None;
            client.cache.wipe();
            client.start(workspace);
            log.push(format!("c{index} #{step} wipe"));
        } else if roll < 16 {
            // Work goes on through an outage, sometimes across a restart.
            client.proxy.refuse(true);
            client.proxy.cut();
            let mut status = client.engine().watch();
            let away = status.wait_for(|s| s.connection != Connection::Online);
            let _ = tokio::time::timeout(Duration::from_secs(5), away).await;
            drop(status);
            if roll >= 14 {
                // The log is now too old to resume from: a snapshot lands on a cache in use.
                let age = "UPDATE change_log SET created_at = now() - interval '8 days' \
                           WHERE workspace_id = $1";
                // One at a time: two that change the same rows at once wait for each other.
                let _alone = AGING.lock().await;
                common::scoped_exec(&pool, workspace, age, &[workspace.as_uuid()]).await;
                log.push(format!("c{index} #{step} aged log"));
            }
            for _ in 0..=rng.below(4) {
                let op = random_op(&mut rng, &client.engine().model(), &users);
                let sent = client.engine().mutate(op.clone());
                log.push(format!("c{index} #{step} offline {op:?} -> {sent:?}"));
            }
            if rng.below(2) == 0 {
                client.engine = None;
                client.start(workspace);
                log.push(format!("c{index} #{step} restart while offline"));
            }
            client.proxy.refuse(false);
        } else {
            let mut status = client.engine().watch();
            let back = status.wait_for(|s| s.connection == Connection::Online);
            let late = tokio::time::timeout(Duration::from_secs(5), back)
                .await
                .is_err();
            drop(status);
            if late {
                // Cut again and again before the server answers, a client backs off up to 30 s;
                // someone who keeps working presses retry. The write below still goes out offline.
                client.engine().retry();
            }
            // A wiped cache is online before its snapshot is in.
            for _ in 0..50 {
                if client.engine().model().states().next().is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let op = random_op(&mut rng, &client.engine().model(), &users);
            let sent = client.engine().mutate(op.clone());
            log.push(format!("c{index} #{step} {op:?} -> {sent:?}"));
        }
        tokio::time::sleep(Duration::from_millis(rng.next() % 4)).await;
    }
    (client, log)
}

/// Polls until `done` holds or `WAIT` passes.
async fn settle(engine: &Engine, done: impl Fn(&Model) -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + WAIT;
    while tokio::time::Instant::now() < deadline {
        if done(&engine.model()) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    done(&engine.model())
}

/// Waits for every write to be confirmed. Under heavy load that can take longer than `WAIT`, so
/// this fails only when nothing moves for `WAIT` (no ack, no cursor advance) or after 120 s.
async fn drained(engine: &Engine) -> bool {
    let progress = || {
        let model = engine.model();
        (model.pending(), model.cursor())
    };
    let started = tokio::time::Instant::now();
    let mut last = progress();
    let mut moved = started;
    while last.0 > 0 {
        if moved.elapsed() > WAIT || started.elapsed() > Duration::from_secs(120) {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        let now = progress();
        if now != last {
            (last, moved) = (now, tokio::time::Instant::now());
        }
    }
    true
}

/// Waits until `same` holds. As in `drained`, a client that is behind and still moves on is slow,
/// not wrong: this fails when its cursor stands still for `WAIT`, or after 120 s.
async fn caught_up(engine: &Engine, same: impl Fn(&Model) -> bool) -> bool {
    let started = tokio::time::Instant::now();
    let mut last = engine.model().cursor();
    while !settle(engine, &same).await {
        let now = engine.model().cursor();
        if now == last || started.elapsed() > Duration::from_secs(120) {
            return false;
        }
        last = now;
    }
    true
}

async fn scoped_rows(pool: &PgPool, workspace: WorkspaceId, sql: &str) -> Vec<String> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    rows
}

/// Projects `user` may read, decided by `domain::can` from what PostgreSQL holds, sorted.
async fn readable_projects(pool: &PgPool, workspace: WorkspaceId, user: UserId) -> Vec<String> {
    let sql = format!(
        "SELECT format('%s %s %s %s', p.id, p.visibility, coalesce(pm.role, '-'), m.role) FROM projects p \
         JOIN memberships m ON m.user_id = '{user}' \
         LEFT JOIN project_members pm ON pm.project_id = p.id AND pm.user_id = m.user_id"
    );
    let mut readable: Vec<String> = scoped_rows(pool, workspace, &sql)
        .await
        .into_iter()
        .filter_map(|row| {
            let [id, visibility, project_role, workspace_role] =
                row.split(' ').collect::<Vec<_>>()[..]
            else {
                panic!("bad row {row}");
            };
            let kind = RoleKind::of(match workspace_role {
                "owner" => WorkspaceRole::Owner,
                "admin" => WorkspaceRole::Admin,
                "member" => WorkspaceRole::Member,
                _ => WorkspaceRole::Guest,
            });
            let actor = Actor {
                user,
                kind,
                rights: kind.rights(),
                project_role: match project_role {
                    "lead" => Some(ProjectRole::Lead),
                    "member" => Some(ProjectRole::Member),
                    "viewer" => Some(ProjectRole::Viewer),
                    _ => None,
                },
                status: MembershipStatus::Active,
                timed_out: false,
            };
            let visibility = if visibility == "private" {
                Visibility::Private
            } else {
                Visibility::Public
            };
            let target = Target {
                visibility,
                assignee: None,
            };
            can(&actor, Action::ViewProject, &target).then(|| id.to_owned())
        })
        .collect();
    readable.sort();
    readable
}

/// Longest one seed may run before it counts as stalled.
const SEED_MAX: Duration = Duration::from_secs(180);

async fn run_seed(
    seed: u64,
    pool: PgPool,
    server: SocketAddr,
    clients: u64,
    ops: u64,
) -> Result<(), String> {
    let slug = format!("sim{seed}");
    let owner = format!("owner{seed}@example.com");
    let (workspace, owner) = loop {
        match bootstrap(&pool, &owner, &slug, &slug).await {
            Ok(made) => break made,
            // The other seeds hold every connection; nothing was written. `SEED_MAX` ends it.
            Err(DbError::Busy) => tokio::time::sleep(Duration::from_millis(100)).await,
            Err(error) => panic!("{error}"),
        }
    };
    let mut users = vec![owner];
    for n in 1..clients {
        let role = match n {
            1 => "admin",
            n if n == clients - 1 => "guest",
            _ => "member",
        };
        users.push(member(&pool, workspace, &format!("u{n}"), role).await);
    }
    // An admin and a member see money from the start, next to the owner.
    for user in users.iter().skip(1).take(2) {
        let sql = "UPDATE memberships SET can_view_financials = true WHERE user_id = $1";
        common::scoped_exec(&pool, workspace, sql, &[user.as_uuid()]).await;
    }
    let mut sims = Vec::new();
    for &user in &users {
        let (token, _) = session(&pool, user).await;
        let mut sim = SimClient {
            user,
            token,
            cache: TempCache::new(),
            proxy: Proxy::start(server).await,
            engine: None,
        };
        sim.start(workspace);
        sims.push(sim);
    }
    for sim in &sims {
        let mut status = sim.engine().watch();
        tokio::time::timeout(
            WAIT,
            status.wait_for(|s| s.connection == Connection::Online),
        )
        .await
        .unwrap()
        .unwrap();
    }

    // Everyone starts with projects to work in; without them most ops would only make more.
    let shared: Vec<ProjectId> = (0..4)
        .map(|_| ProjectId::from_uuid(Uuid::now_v7()))
        .collect();
    for (n, &id) in shared.iter().enumerate() {
        let private = n % 2 == 1;
        let make = Op::CreateProject {
            id,
            name: format!("Shared {n}"),
            key: format!("S{n}"),
            color: "#5E6AD2".into(),
            visibility: if private {
                Visibility::Private
            } else {
                Visibility::Public
            },
            states: Vec::new(),
        };
        sims[0].engine().mutate(make).unwrap();
        // Everyone in the public ones; in the private ones the guest and half of the members.
        for (at, &user) in users.iter().enumerate().skip(1) {
            if user == users[users.len() - 1] || !private || at % 2 == 0 {
                let role = Some(ProjectRole::Member);
                let project = id;
                let join = Op::SetProjectRole {
                    project,
                    user,
                    role,
                };
                sims[0].engine().mutate(join).unwrap();
            }
        }
    }
    for sim in &sims {
        let ready = |m: &Model| m.states().any(|s| s.project == shared[2]);
        if !settle(sim.engine(), ready).await {
            return Err(format!(
                "SIM_SEED={seed}: the shared projects never arrived"
            ));
        }
    }

    let phase = std::time::Instant::now();
    let runs = sims.into_iter().enumerate().map(|(index, sim)| {
        let users = users.clone();
        tokio::spawn(run_client(
            pool.clone(),
            seed,
            index,
            sim,
            workspace,
            users,
            ops,
        ))
    });
    let mut sims = Vec::new();
    let mut log = Vec::new();
    for run in futures_util::future::join_all(runs).await {
        let (sim, client_log) = run.unwrap();
        sims.push(sim);
        log.extend(client_log);
    }
    let sent = log.iter().filter(|l| l.contains("-> Ok(")).count();
    let refused = log.iter().filter(|l| l.contains("-> Err(")).count();
    eprintln!(
        "seed {seed}: {sent} sent, {refused} refused while offline, {} log lines",
        log.len()
    );
    let aged = log.iter().filter(|l| l.ends_with("aged log")).count();
    let mut kinds = std::collections::BTreeMap::<&str, usize>::new();
    for line in log.iter().filter(|l| l.contains("-> ")) {
        let from = line.find(|c: char| c.is_ascii_uppercase()).unwrap();
        let op = line[from..].split([' ', '{']).next().unwrap();
        *kinds.entry(op).or_default() += 1;
    }
    eprintln!("seed {seed}: {aged} aged logs; {kinds:?}");
    let ops_took = phase.elapsed();
    let phase = std::time::Instant::now();
    let fail = |what: String| {
        let tail = log
            .iter()
            .rev()
            .take(40)
            .rev()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        Err(format!("SIM_SEED={seed}: {what}\nlast ops:\n{tail}"))
    };

    // The faults are over. A client may be waiting out a retry delay of up to 30 s; a fresh token
    // wakes it, as a token refresh does in the app. From here on every client must keep
    // making progress, so a stall is a real one.
    for sim in &sims {
        sim.engine().set_token(sim.token.clone());
    }
    for (index, sim) in sims.iter().enumerate() {
        if !drained(sim.engine()).await {
            return fail(format!(
                "client {index} stopped making progress with {} pending ops ({:?})",
                sim.engine().model().pending(),
                *sim.engine().watch().borrow()
            ));
        }
    }
    let drain_took = phase.elapsed();
    let phase = std::time::Instant::now();
    let mut loaded = Duration::ZERO;
    for (index, sim) in sims.iter().enumerate() {
        let fresh_cache = TempCache::new();
        let fresh = engine(server, workspace, sim.user, &sim.token, &fresh_cache);
        // Its first picture has to be in before there is anything to compare with. Not `WAIT`:
        // with every seed at work the server has a queue of them. `SEED_MAX` ends it.
        let asked = std::time::Instant::now();
        while fresh.model().cursor() == 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        loaded = loaded.max(asked.elapsed());
        let same = |_: &Model| {
            let theirs = visible(&fresh.model());
            !theirs.is_empty() && theirs == visible(&sim.engine().model())
        };
        if !caught_up(sim.engine(), same).await {
            let (mine, theirs) = (visible(&sim.engine().model()), visible(&fresh.model()));
            let extra: Vec<_> = mine
                .iter()
                .filter(|r| !theirs.contains(r))
                .take(5)
                .collect();
            let missing: Vec<_> = theirs
                .iter()
                .filter(|r| !mine.contains(r))
                .take(5)
                .collect();
            // Every step that named a project or person of the first row that differs, oldest first.
            let ids: Vec<&str> = extra
                .iter()
                .chain(&missing)
                .take(1)
                .flat_map(|row| row.split(|c: char| !c.is_ascii_hexdigit() && c != '-'))
                .filter(|word| word.len() == 36)
                .collect();
            let mut steps: Vec<&String> = log
                .iter()
                .filter(|line| ids.iter().any(|id| line.contains(id)))
                .filter(|line| line.contains("Role") || line.contains("CreateProject"))
                .collect();
            steps.sort_by_key(|line| line.rsplit("Ok(").next().map(str::to_owned));
            let own: Vec<&String> = log
                .iter()
                .filter(|line| line.starts_with(&format!("c{index} ")) && !line.contains(" -> "))
                .collect();
            return fail(format!(
                "client {index} ({}) diverged: {} rows at {}, a fresh one {} at {}\nextra: {extra:#?}\nmissing: {missing:#?}\n\
                 steps: {steps:#?}\nits faults: {own:#?}",
                sim.user,
                mine.len(),
                sim.engine().model().cursor(),
                theirs.len(),
                fresh.model().cursor()
            ));
        }
    }

    let db_issues = scoped_rows(
        &pool,
        workspace,
        "SELECT format('%s %s %s %s %s %s', project_id, id, number, title, state_id, \
         CASE WHEN archived_at IS NULL THEN 'false' ELSE 'true' END) AS r FROM issues ORDER BY r",
    )
    .await;
    let mut readable_counts = Vec::new();
    for (index, sim) in sims.iter().enumerate() {
        let readable = readable_projects(&pool, workspace, sim.user).await;
        let expected: Vec<&String> = db_issues
            .iter()
            .filter(|row| readable.iter().any(|p| row.starts_with(p.as_str())))
            .collect();
        readable_counts.push(expected.len());
        let mut shown: Vec<String> = sim
            .engine()
            .model()
            .issues()
            .map(|i| {
                format!(
                    "{} {} {} {} {} {}",
                    i.project, i.id, i.number, i.title, i.state, i.archived
                )
            })
            .collect();
        shown.sort();
        let mut projects: Vec<String> = sim
            .engine()
            .model()
            .projects()
            .map(|p| p.id.to_string())
            .collect();
        projects.sort();
        if shown.iter().collect::<Vec<_>>() != expected || projects != readable {
            return fail(format!(
                "client {index} differs from PostgreSQL filtered by domain::can: \
                 {} issues vs {}, {} projects vs {}",
                shown.len(),
                expected.len(),
                projects.len(),
                readable.len()
            ));
        }
    }
    eprintln!(
        "seed {seed}: issues readable per client {readable_counts:?}; ops {ops_took:.1?}, drain {drain_took:.1?}, compare {:.1?}, slowest fresh one {loaded:.1?}",
        phase.elapsed()
    );
    for (index, sim) in sims.iter().enumerate() {
        let model = sim.engine().model();
        let money = !model.rates().is_empty()
            || model.currency().is_some()
            || model.projects().any(|p| {
                model.project_cost(p.id).is_some()
                    || model.budget(p.id, BudgetKind::Money).is_some()
            });
        if money != model.finance() {
            return fail(format!(
                "client {index}: finance {} but holds money {money}",
                model.finance()
            ));
        }
    }
    let mut numbers = HashSet::new();
    for issue in sims[0].engine().model().issues() {
        if issue.number == 0 || !numbers.insert((issue.project, issue.number)) {
            return fail(format!(
                "bad issue number {} in {}",
                issue.number, issue.project
            ));
        }
    }
    Ok(())
}

#[sqlx::test(migrations = "../../migrations")]
async fn clients_converge_under_random_faults(pool: PgPool) {
    sqlx::query(
        "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET synchronous_commit = off', current_database()); END $$",
    )
    .execute(&pool)
    .await
    .unwrap();
    // Only in this throwaway database: `run_client` makes the log look old, which no update may
    // do to a real one.
    sqlx::query("ALTER TABLE change_log DISABLE TRIGGER change_log_no_update")
        .execute(&pool)
        .await
        .unwrap();
    // `#[sqlx::test]` runs on one thread; the server, proxies and clients of every seed would
    // share it and queue behind each other. They get a runtime with a thread per core instead.
    let options = (*pool.connect_options()).clone();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let failures = tokio::task::spawn_blocking(move || runtime.block_on(simulate(options)))
        .await
        .unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Runs every seed against one server; returns the failures.
async fn simulate(options: sqlx::postgres::PgConnectOptions) -> Vec<String> {
    let pool = PgPoolOptions::new()
        .max_connections(40)
        .connect_with(options)
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let clients = knob("SIM_CLIENTS", 8);
    let ops = knob("SIM_OPS", 100);
    let seeds: Vec<u64> = match std::env::var("SIM_SEED").ok().and_then(|s| s.parse().ok()) {
        Some(seed) => vec![seed],
        None => (0..knob("SIM_SEEDS", 4)).collect(),
    };
    let total = seeds.len();
    let failures: Vec<String> = stream::iter(seeds)
        .map(|seed| {
            let pool = pool.clone();
            async move {
                // A stalled seed fails with its number instead of hanging the whole run.
                // Each in a task of its own: in one, all of them would wait for one processor.
                let run = run_seed(seed, pool, server, clients, ops);
                match tokio::spawn(tokio::time::timeout(SEED_MAX, run)).await {
                    Ok(Ok(result)) => result,
                    Ok(Err(_)) => Err(format!("seed {seed} stalled past {SEED_MAX:?}")),
                    Err(error) => Err(format!("SIM_SEED={seed}: {error}")),
                }
            }
        })
        .buffer_unordered(usize::try_from(knob("SIM_PARALLEL", 16)).unwrap())
        .filter_map(|result| async move { result.err() })
        .collect()
        .await;
    // Closing waits for connections the still-running server holds; do not wait forever.
    let _ = tokio::time::timeout(Duration::from_secs(10), pool.close()).await;
    eprintln!(
        "sim: {}/{total} seeds converged ({clients} clients x {ops} ops)",
        total - failures.len()
    );
    failures
}
