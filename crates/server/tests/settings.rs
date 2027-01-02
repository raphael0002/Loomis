//! What Settings asks of the server: who may, and what others see of it.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{Client, Server, member, open, scoped_exec, session, start};
use domain::{RoleKind, UserId, WorkspaceId};
use protocol::{
    AuditEntry, AuditKind, AuditPage, InviteLink, InviteLinkChange, MemberRow, MyWorkspace, Op,
    Provider, RejectCode, Row, SessionRow, WorkspaceRow,
};
use reqwest::{Method, StatusCode};
use server::bootstrap;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

const CLOSE_POLICY: u16 = 1008;
const EVERYONE: [RoleKind; 5] = RoleKind::BUILT_IN;

struct World {
    pool: PgPool,
    server: Server,
    workspace: WorkspaceId,
    owner: UserId,
}

impl World {
    async fn new(pool: PgPool) -> Self {
        let (workspace, owner) = bootstrap(&pool, "ada@acme.studio", "acme", "Acme")
            .await
            .unwrap();
        let server = start(pool.clone()).await;
        Self {
            pool,
            server,
            workspace,
            owner,
        }
    }

    /// Someone new with the built-in role `kind`.
    async fn person(&self, name: &str, kind: RoleKind) -> UserId {
        let base = match kind {
            RoleKind::Owner => "owner",
            RoleKind::Admin => "admin",
            RoleKind::Guest => "guest",
            _ => "member",
        };
        let user = member(&self.pool, self.workspace, name, base).await;
        if kind == RoleKind::TeamLead {
            let sql = "UPDATE memberships SET role_id = \
                       (SELECT id FROM roles WHERE kind = 'team_lead') WHERE user_id = $1";
            scoped_exec(&self.pool, self.workspace, sql, &[user.as_uuid()]).await;
        }
        user
    }

    /// One person in each built-in role.
    async fn people(&self) -> Vec<(RoleKind, UserId)> {
        let mut people = Vec::new();
        for kind in EVERYONE {
            let name = format!("{kind:?}").to_lowercase();
            people.push((kind, self.person(&name, kind).await));
        }
        people
    }

    async fn connect(&self, user: UserId) -> (Client, Vec<Row>) {
        self.connect_as(&session(&self.pool, user).await).await
    }

    async fn connect_as(&self, token: &str) -> (Client, Vec<Row>) {
        let mut client = Client::connect(&self.server, self.workspace, token).await;
        let rows = client.hello(0).await.rows;
        (client, rows)
    }

    async fn request(&self, method: Method, path: &str, token: &str) -> StatusCode {
        let url = format!("{}{path}", self.server.http);
        let request = reqwest::Client::new()
            .request(method, url)
            .bearer_auth(token);
        request.send().await.unwrap().status()
    }

    async fn audit(&self) -> Vec<(String, String)> {
        audit_of(&self.pool, self.workspace).await
    }
}

async fn audit_of(pool: &PgPool, workspace: WorkspaceId) -> Vec<(String, String)> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query_as("SELECT kind, what FROM audit_log ORDER BY at, id")
        .fetch_all(&mut *tx)
        .await
        .unwrap()
}

/// A sign-in made with `provider`.
async fn signed_in(pool: &PgPool, user: UserId, provider: &str) -> String {
    let token = session(pool, user).await;
    sqlx::query("UPDATE sessions SET provider = $2 WHERE access_hash = $1")
        .bind(Sha256::digest(token.as_bytes()).to_vec())
        .bind(provider)
        .execute(pool)
        .await
        .unwrap();
    token
}

fn workspace_in(rows: &[Row]) -> &WorkspaceRow {
    rows.iter()
        .find_map(|row| match row {
            Row::Workspace(workspace) => Some(workspace),
            _ => None,
        })
        .unwrap()
}

fn member_in(rows: &[Row], user: UserId) -> &MemberRow {
    rows.iter()
        .find_map(|row| match row {
            Row::Member(member) if member.user == user => Some(member),
            _ => None,
        })
        .unwrap()
}

fn rename(name: &str) -> Op {
    Op::RenameWorkspace { name: name.into() }
}

fn security(idle_days: Option<u16>, providers: &[Provider]) -> Op {
    Op::SetSecurity {
        idle_days,
        providers: providers.to_vec(),
    }
}

fn profile(name: &str, title: &str, day: Option<(u16, u16)>) -> Op {
    Op::SetProfile {
        name: name.into(),
        title: title.into(),
        starts: day.map(|day| day.0),
        ends: day.map(|day| day.1),
    }
}

const ALL: [Provider; 3] = [Provider::Google, Provider::Microsoft, Provider::GitHub];

#[sqlx::test(migrations = "../../migrations")]
async fn everyone_reads_the_workspace_and_only_who_runs_it_changes_it(pool: PgPool) {
    let world = World::new(pool).await;
    let (mut watcher, _) = world.connect(world.owner).await;
    for (kind, user) in world.people().await {
        let (mut client, rows) = world.connect(user).await;
        let before = workspace_in(&rows).clone();
        assert_eq!(before.idle_days, None, "{kind:?}");
        assert_eq!(before.providers, ALL, "{kind:?}");
        let runs = matches!(kind, RoleKind::Owner | RoleKind::Admin);
        let name = format!("Acme {kind:?}");
        if runs {
            client.ack(rename(&format!(" {name} "))).await;
            watcher
                .changes_until(|c| matches!(&c.row, Row::Workspace(w) if w.name == name))
                .await;
            client.ack(security(None, &ALL)).await;
        } else {
            for op in [rename(&name), security(Some(7), &ALL)] {
                assert_eq!(client.reject(op).await, RejectCode::Forbidden, "{kind:?}");
            }
        }
    }
    let own = signed_in(&world.pool, world.owner, "google").await;
    let (mut owner, _) = world.connect_as(&own).await;
    for op in [
        rename("  "),
        rename("two\nlines"),
        rename(&"x".repeat(101)),
        security(Some(2), &ALL),
        security(Some(0), &ALL),
        security(None, &[]),
    ] {
        assert_eq!(
            owner.reject(op.clone()).await,
            RejectCode::Invalid,
            "{op:?}"
        );
    }
    let twice = [Provider::GitHub, Provider::Google, Provider::GitHub];
    owner.ack(security(Some(7), &twice)).await;
    let (_, rows) = world.connect(world.owner).await;
    let row = workspace_in(&rows);
    assert_eq!(row.idle_days, Some(7));
    assert_eq!(row.providers, [Provider::Google, Provider::GitHub]);
    let log = world.audit().await;
    for what in [
        "Renamed the workspace to Acme Admin",
        "Set sign-ins to end after 7 days without use",
        "Set sign-in methods to Google, GitHub",
    ] {
        let entry = ("security".to_owned(), what.to_owned());
        assert_eq!(log.iter().filter(|e| **e == entry).count(), 1, "{what}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sign_in_method_turned_off_closes_the_workspace_to_it(pool: PgPool) {
    let world = World::new(pool).await;
    let user = world.person("mia", RoleKind::Member).await;
    let github = signed_in(&world.pool, user, "github").await;
    let google = signed_in(&world.pool, user, "google").await;
    let older = session(&world.pool, user).await;
    let (mut out, _) = world.connect_as(&github).await;
    let (mut stays, _) = world.connect_as(&google).await;

    let own = signed_in(&world.pool, world.owner, "google").await;
    let (mut owner, _) = world.connect_as(&own).await;
    let locked_out = owner.reject(security(None, &[Provider::GitHub])).await;
    assert_eq!(locked_out, RejectCode::Invalid, "their own method");
    owner.ack(security(None, &[Provider::Google])).await;
    assert_eq!(out.close_code().await, Some(CLOSE_POLICY));
    stays.ack(profile("Mia", "", None)).await;

    let issues = format!("/api/v1/workspaces/{}/issues", world.workspace);
    let file = Uuid::now_v7();
    let upload = format!(
        "/attachments?workspace={}&issue={file}&id={file}&name=a.txt",
        world.workspace
    );
    let import = format!(
        "/api/v1/workspaces/{}/projects/{file}/import",
        world.workspace
    );
    let refused = open(&world.server, world.workspace, Some(&github)).await;
    assert_eq!(refused.err(), Some(403));
    for (method, path) in [(Method::GET, &issues), (Method::POST, &upload)] {
        let status = world.request(method, path, &github).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let body = serde_json::json!({ "format": "csv", "csv": "Title\nA" });
    let imported = reqwest::Client::new()
        .post(format!("{}{import}", world.server.http))
        .bearer_auth(&github)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(imported.status(), StatusCode::FORBIDDEN);
    for token in [&google, &older] {
        let status = world.request(Method::GET, &issues, token).await;
        assert_eq!(status, StatusCode::OK);
        world.connect_as(token).await;
    }
}

async fn refresh(world: &World, token: &str) -> StatusCode {
    reqwest::Client::new()
        .post(format!("{}/auth/refresh", world.server.http))
        .json(&serde_json::json!({ "refresh_token": format!("{token}-refresh") }))
        .send()
        .await
        .unwrap()
        .status()
}

async fn unused_for(pool: &PgPool, user: UserId, hours: i32) {
    sqlx::query(
        "UPDATE sessions SET last_used_at = now() - make_interval(hours => $2) \
         WHERE user_id = $1",
    )
    .bind(user.as_uuid())
    .bind(hours)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unused_sign_in_ends_by_the_strictest_workspace(pool: PgPool) {
    let world = World::new(pool).await;
    let (other, _) = bootstrap(&world.pool, "ada@acme.studio", "beta", "Beta")
        .await
        .unwrap();
    let (kept, ended) = (
        session(&world.pool, world.owner).await,
        session(&world.pool, world.owner).await,
    );
    unused_for(&world.pool, world.owner, 24 * 8).await;
    assert_eq!(refresh(&world, &kept).await, StatusCode::OK, "no limit");

    for (workspace, days) in [(world.workspace, 30), (other, 7)] {
        let sql = format!("UPDATE workspaces SET idle_days = {days}");
        scoped_exec(&world.pool, workspace, &sql, &[]).await;
    }
    unused_for(&world.pool, world.owner, 24 * 7 - 1).await;
    let fresh = session(&world.pool, world.owner).await;
    unused_for(&world.pool, world.owner, 24 * 7 - 1).await;
    assert_eq!(
        refresh(&world, &fresh).await,
        StatusCode::OK,
        "within 7 days"
    );
    let (mut open, _) = world.connect_as(&ended).await;
    unused_for(&world.pool, world.owner, 24 * 7 + 1).await;
    assert_eq!(refresh(&world, &ended).await, StatusCode::UNAUTHORIZED);
    assert_eq!(open.close_code().await, Some(CLOSE_POLICY));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_profile_is_ones_own_and_the_name_shows_everywhere(pool: PgPool) {
    let world = World::new(pool).await;
    let mia = world.person("mia", RoleKind::Member).await;
    let (other, boss) = bootstrap(&world.pool, "bo@beta.studio", "beta", "Beta")
        .await
        .unwrap();
    let join = "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')";
    scoped_exec(&world.pool, other, join, &[other.as_uuid(), mia.as_uuid()]).await;
    let token = session(&world.pool, boss).await;
    let mut elsewhere = Client::connect(&world.server, other, &token).await;
    elsewhere.hello(0).await;

    let (mut client, _) = world.connect(mia).await;
    for op in [
        profile(" ", "", None),
        profile("Mia", &"t".repeat(61), None),
        profile("Mia", "", Some((540, 1440))),
        profile("Mia", "", Some((540, 540))),
        Op::SetProfile {
            name: "Mia".into(),
            title: String::new(),
            starts: Some(540),
            ends: None,
        },
    ] {
        assert_eq!(client.reject(op).await, RejectCode::Invalid);
    }
    client
        .ack(profile(" Mia Moe ", " Designer ", Some((540, 1020))))
        .await;
    let renamed = |c: &protocol::Change| matches!(&c.row, Row::Member(m) if m.name == "Mia Moe");
    let seen = elsewhere.changes_until(renamed).await;
    let rows: Vec<Row> = seen.into_iter().map(|change| change.row).collect();
    assert_eq!(
        member_in(&rows, mia).title,
        "",
        "a title is for one workspace"
    );

    let (_, rows) = world.connect(world.owner).await;
    let row = member_in(&rows, mia);
    assert_eq!(
        (row.name.as_str(), row.title.as_str()),
        ("Mia Moe", "Designer")
    );
    assert_eq!((row.starts, row.ends), (Some(540), Some(1020)));
    assert_eq!(row.week_minutes, 2400);
    let owner = member_in(&rows, world.owner);
    assert_eq!(
        (owner.name.as_str(), owner.starts),
        ("ada", None),
        "untouched"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn agreed_hours_are_set_by_who_manages_the_person(pool: PgPool) {
    let world = World::new(pool).await;
    let sam = world.person("sam", RoleKind::Member).await;
    let hours = |user, minutes| Op::SetWeekHours { user, minutes };
    let mut guest = None;
    for (kind, user) in world.people().await {
        let (mut client, _) = world.connect(user).await;
        if matches!(kind, RoleKind::Owner | RoleKind::Admin) {
            client.ack(hours(sam, 1920)).await;
            client.ack(hours(user, 1800)).await;
            assert_eq!(client.reject(hours(sam, 10_081)).await, RejectCode::Invalid);
        } else {
            for whose in [sam, user] {
                let code = client.reject(hours(whose, 60)).await;
                assert_eq!(code, RejectCode::Forbidden, "{kind:?}");
            }
        }
        if kind == RoleKind::Admin {
            let code = client.reject(hours(world.owner, 60)).await;
            assert_eq!(code, RejectCode::Forbidden, "an owner's");
        }
        if kind == RoleKind::Guest {
            guest = Some(user);
        }
    }
    let (_, rows) = world.connect(world.owner).await;
    assert_eq!(member_in(&rows, sam).week_minutes, 1920);
    let (_, rows) = world.connect(guest.unwrap()).await;
    assert_eq!(member_in(&rows, sam).week_minutes, 2400, "not for guests");
    let entry = ("member".to_owned(), "Set sam's week to 32h".to_owned());
    assert!(world.audit().await.contains(&entry));
}

async fn read<T: serde::de::DeserializeOwned>(world: &World, path: &str, token: &str) -> T {
    let url = format!("{}{path}", world.server.http);
    let response = reqwest::Client::new().get(url).bearer_auth(token);
    let response = response.send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    response.json().await.unwrap()
}

/// `path` is refused to every built-in role but owners and admins, to a stranger, to someone
/// without a sign-in, and to a sign-in the workspace turned off.
async fn only_admins(world: &World, method: Method, path: &str) {
    for (kind, user) in world.people().await {
        let token = session(&world.pool, user).await;
        let status = world.request(method.clone(), path, &token).await;
        if matches!(kind, RoleKind::Owner | RoleKind::Admin) {
            assert_eq!(status, StatusCode::OK, "{kind:?} {path}");
        } else {
            assert_eq!(status, StatusCode::FORBIDDEN, "{kind:?} {path}");
        }
    }
    let (_, stranger) = bootstrap(&world.pool, "bo@beta.studio", "beta", "Beta")
        .await
        .unwrap();
    let stranger = session(&world.pool, stranger).await;
    let status = world.request(method.clone(), path, &stranger).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "stranger {path}");
    let status = world.request(method.clone(), path, "nonsense").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    let sql = "UPDATE workspaces SET providers = '{google}'";
    scoped_exec(&world.pool, world.workspace, sql, &[]).await;
    let github = signed_in(&world.pool, world.owner, "github").await;
    let status = world.request(method, path, &github).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "method off {path}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_owners_and_admins_read_the_audit_log(pool: PgPool) {
    let world = World::new(pool).await;
    let path = format!("/workspaces/{}/audit", world.workspace);
    only_admins(&world, Method::GET, &path).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_owners_and_admins_export_the_audit_log(pool: PgPool) {
    let world = World::new(pool).await;
    let path = format!("/workspaces/{}/audit/export", world.workspace);
    only_admins(&world, Method::GET, &path).await;
    let exported = ("private".to_owned(), "Exported the audit log".to_owned());
    let log = world.audit().await;
    let count = log.iter().filter(|entry| **entry == exported).count();
    assert_eq!(count, 2, "one per export, none for the refused");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_audit_log_pages_filters_and_exports_safely(pool: PgPool) {
    let world = World::new(pool).await;
    let sam = world.person("sam", RoleKind::Admin).await;
    let token = session(&world.pool, world.owner).await;
    let add = "INSERT INTO audit_log (id, workspace_id, at, actor_id, kind, what) \
               SELECT gen_random_uuid(), m.workspace_id, \
                      now() - make_interval(mins => n / 2), $1, \
                      (ARRAY['role', 'member', 'security', 'private', 'sign_in'])[n % 5 + 1], \
                      'Entry ' || n \
               FROM generate_series(1, 120) n JOIN memberships m ON m.user_id = $1";
    scoped_exec(&world.pool, world.workspace, add, &[sam.as_uuid()]).await;
    let (beta, _) = bootstrap(&world.pool, "bo@beta.studio", "beta", "Beta")
        .await
        .unwrap();
    let foreign = "INSERT INTO audit_log (id, workspace_id, kind, what) \
                   VALUES (gen_random_uuid(), $1, 'role', 'Entry elsewhere')";
    scoped_exec(&world.pool, beta, foreign, &[beta.as_uuid()]).await;

    let path = format!("/workspaces/{}/audit", world.workspace);
    let mut seen: Vec<AuditEntry> = Vec::new();
    let mut sizes = Vec::new();
    let mut before = String::new();
    loop {
        let page: AuditPage = read(&world, &format!("{path}{before}"), &token).await;
        sizes.push(page.entries.len());
        seen.extend(page.entries);
        before = format!("?before={}", seen.last().unwrap().id);
        if !page.more {
            break;
        }
    }
    assert_eq!(sizes, [50, 50, 20], "two entries share each instant");
    assert!(seen.is_sorted_by(|a, b| (a.at_ms, a.id) > (b.at_ms, b.id)));
    assert!(seen.iter().all(|entry| entry.actor == Some(sam)));

    let part =
        async |query: &str| -> AuditPage { read(&world, &format!("{path}?{query}"), &token).await };
    let total = |page: &AuditPage| -> i64 { page.counts.iter().map(|count| count.count).sum() };
    let last = part("skip=100&limit=50").await;
    assert_eq!((&last.entries[..], last.more), (&seen[100..], false));
    assert_eq!(total(&last), 120, "every page says how many there are");
    assert_eq!(
        part("limit=1000").await.entries.len(),
        100,
        "a page has an end"
    );
    assert_eq!(part("limit=0").await.entries.len(), 1);

    let kinds = async |query: &str| -> Vec<AuditKind> {
        let page: AuditPage = read(&world, &format!("{path}?{query}"), &token).await;
        let mut kinds: Vec<_> = page.entries.iter().map(|entry| entry.kind).collect();
        kinds.sort_unstable_by_key(|kind| kind.name());
        kinds.dedup();
        kinds
    };
    assert_eq!(kinds("kind=role").await, [AuditKind::Role]);
    assert_eq!(
        kinds("kind=security").await,
        [AuditKind::Security, AuditKind::SignIn]
    );
    assert_eq!(kinds("kind=hologram").await, []);
    let found = async |q: &str| -> usize {
        let page: AuditPage = read(&world, &format!("{path}?q={q}"), &token).await;
        page.entries.len()
    };
    assert_eq!(found("entry%20120").await, 1);
    assert_eq!(found("SAM").await, 50, "by who did it");
    assert_eq!(found("%25").await, 0, "no wildcards");
    assert_eq!(found("elsewhere").await, 0);

    let sql = "UPDATE users SET name = '=HYPERLINK(\"x\")' WHERE id = $1";
    scoped_exec(&world.pool, world.workspace, sql, &[sam.as_uuid()]).await;
    let export = format!("{}{path}/export", world.server.http);
    let response = reqwest::Client::new().get(export).bearer_auth(&token);
    let response = response.send().await.unwrap();
    assert_eq!(
        response.headers()["content-type"],
        "text/csv; charset=utf-8"
    );
    let csv = response.text().await.unwrap();
    assert_eq!(csv.lines().count(), 121);
    assert!(
        csv.contains(r#","'=HYPERLINK(""x"")","sam@example.com","#),
        "{csv}"
    );
    assert!(!csv.contains("elsewhere"));
    let newest: AuditPage = read(&world, &path, &token).await;
    let entry = &newest.entries[0];
    assert_eq!(entry.what, "Exported the audit log");
    assert_eq!(
        (entry.kind, entry.actor),
        (AuditKind::Private, Some(world.owner))
    );
    // That export is newer than the first page somebody opened: it moves nothing on their pages.
    let second = part(&format!("upto={}&skip=25&limit=25", seen[0].id)).await;
    assert_eq!((&second.entries[..], second.more), (&seen[25..50], true));
    assert_eq!((total(&second), total(&newest)), (120, 121));
}

/// Every entry says where it was done from, and the log is narrowed by each of these.
#[sqlx::test(migrations = "../../migrations")]
async fn the_audit_log_knows_where_from_and_narrows_to_it(pool: PgPool) {
    let world = World::new(pool).await;
    let sam = world.person("sam", RoleKind::Admin).await;
    let sams = signed_in(&world.pool, sam, "google").await;
    let token = session(&world.pool, world.owner).await;
    let path = format!("/workspaces/{}/audit", world.workspace);
    let export = async |token: &str, ip: &str, query: &str| -> String {
        let url = format!("{}{path}/export{query}", world.server.http);
        let request = reqwest::Client::new().get(url).bearer_auth(token);
        let request = request
            .header("user-agent", "Loomis/9.9 (windows)")
            .header("x-forwarded-for", ip);
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        response.text().await.unwrap()
    };
    export(&sams, "203.0.113.9", "").await;
    export(&token, "198.51.100.7", "").await;
    let long_ago = "INSERT INTO audit_log (id, workspace_id, at, actor_id, kind, what) \
                    VALUES (gen_random_uuid(), (SELECT workspace_id FROM memberships \
                            WHERE user_id = $1), now() - interval '40 days', $1, 'work', 'Old')";
    scoped_exec(&world.pool, world.workspace, long_ago, &[sam.as_uuid()]).await;

    let all: AuditPage = read(&world, &path, &token).await;
    let [owners, sams_own, old] = &all.entries[..] else {
        panic!("{:?}", all.entries);
    };
    assert_eq!(sams_own.app, "Loomis/9.9 (windows)");
    assert_eq!(sams_own.ip.as_deref(), Some("203.0.113.9"));
    assert_eq!(sams_own.provider, Some(Provider::Google));
    assert!(sams_own.session.is_some() && sams_own.session != owners.session);
    assert_eq!((old.kind, old.ip.as_deref()), (AuditKind::Work, None));
    let count = |page: &AuditPage, kind: AuditKind| {
        let found = page.counts.iter().find(|count| count.kind == kind);
        found.map_or(0, |found| found.count)
    };
    assert_eq!(count(&all, AuditKind::Private), 2);
    assert_eq!(count(&all, AuditKind::Work), 1);

    let found =
        async |query: &str| -> AuditPage { read(&world, &format!("{path}?{query}"), &token).await };
    let of_sam = found(&format!("person={sam}")).await;
    assert_eq!(of_sam.entries.len(), 2);
    let work = found("kind=work").await;
    assert_eq!(work.entries.len(), 1);
    assert_eq!(count(&work, AuditKind::Private), 2, "every kind is counted");
    assert_eq!(
        found("ip=203.0.113.9").await.entries,
        std::slice::from_ref(sams_own)
    );
    assert_eq!(found("ip=nonsense").await.entries, []);
    assert_eq!(found("q=198.51").await.entries.len(), 1);
    let recent = found(&format!("from_ms={}", sams_own.at_ms - 1000)).await;
    assert_eq!(recent.entries.len(), 2);
    let before = found(&format!("until_ms={}", sams_own.at_ms - 1000)).await;
    assert_eq!(before.entries, std::slice::from_ref(old));

    let csv = export(&token, "198.51.100.7", &format!("?person={sam}")).await;
    assert_eq!(csv.lines().count(), 3, "{csv}");
    assert!(
        csv.contains(r#""203.0.113.9","Loomis/9.9 (windows)","google""#),
        "{csv}"
    );
    let newest: AuditPage = read(&world, &path, &token).await;
    assert_eq!(newest.entries[0].what, "Exported a part of the audit log");
}

/// Signing out is an entry in each workspace of the person.
#[sqlx::test(migrations = "../../migrations")]
async fn signing_out_is_in_the_audit_log(pool: PgPool) {
    let world = World::new(pool).await;
    let sam = world.person("sam", RoleKind::Member).await;
    let sams = session(&world.pool, sam).await;
    let out = world.request(Method::POST, "/auth/sign-out", &sams).await;
    assert!(out.is_success(), "{out}");
    let said = world.audit().await;
    let entry = ("sign_in".to_owned(), "Signed out".to_owned());
    assert!(said.contains(&entry), "{said:?}");
}

async fn put_link(world: &World, token: &str, change: InviteLinkChange) -> reqwest::Response {
    let url = format!(
        "{}/workspaces/{}/invite-link",
        world.server.http, world.workspace
    );
    let request = reqwest::Client::new().put(url).bearer_auth(token);
    request.json(&change).send().await.unwrap()
}

async fn changed(world: &World, token: &str, change: InviteLinkChange) -> InviteLink {
    let response = put_link(world, token, change).await;
    assert_eq!(response.status(), StatusCode::OK, "{change:?}");
    response.json().await.unwrap()
}

/// The link's page on this test's server.
fn join_url(world: &World, link: &InviteLink) -> String {
    let url = link.url.as_deref().unwrap();
    let code = url.rsplit_once("/join/").unwrap().1;
    format!("{}/join/{code}", world.server.http)
}

async fn ask(url: &str, email: &str) -> (StatusCode, String) {
    let form = [("email", email)];
    let response = reqwest::Client::new().post(url).form(&form);
    let response = response.send().await.unwrap();
    (response.status(), response.text().await.unwrap())
}

/// Addresses with an invitation, and with a queued mail, in the order they came.
async fn invited(world: &World) -> (Vec<String>, Vec<String>) {
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let invitations = sqlx::query_scalar("SELECT email FROM invitations ORDER BY id")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let mails = sqlx::query_scalar("SELECT to_email FROM mail_outbox ORDER BY id")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    (invitations, mails)
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_who_manages_members_sees_or_changes_the_invite_link(pool: PgPool) {
    let world = World::new(pool).await;
    for (kind, user) in world.people().await {
        let token = session(&world.pool, user).await;
        for change in [InviteLinkChange::On, InviteLinkChange::Reset] {
            let status = put_link(&world, &token, change).await.status();
            if matches!(kind, RoleKind::Owner | RoleKind::Admin) {
                assert_eq!(status, StatusCode::OK, "{kind:?}");
            } else {
                assert_eq!(status, StatusCode::FORBIDDEN, "{kind:?}");
            }
        }
    }
    let path = format!("/workspaces/{}/invite-link", world.workspace);
    let gus = world.person("gus", RoleKind::Guest).await;
    let guest = session(&world.pool, gus).await;
    let status = world.request(Method::GET, &path, &guest).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let sql = "UPDATE memberships SET status = 'archived' WHERE user_id = $1";
    scoped_exec(&world.pool, world.workspace, sql, &[world.owner.as_uuid()]).await;
    let suspended = session(&world.pool, world.owner).await;
    let status = world.request(Method::GET, &path, &suspended).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "suspended");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_invite_link_goes_on_off_and_gets_another_address(pool: PgPool) {
    let world = World::new(pool).await;
    let token = session(&world.pool, world.owner).await;
    let path = format!("/workspaces/{}/invite-link", world.workspace);
    let off: InviteLink = read(&world, &path, &token).await;
    assert_eq!((off.url, off.expires_ms), (None, None));
    assert_eq!(off.domain.as_deref(), Some("acme.studio"));
    let early = put_link(&world, &token, InviteLinkChange::Reset).await;
    assert_eq!(early.status(), StatusCode::BAD_REQUEST, "nothing to reset");

    let on = changed(&world, &token, InviteLinkChange::On).await;
    let again = changed(&world, &token, InviteLinkChange::On).await;
    assert_eq!(on.url, again.url);
    let days = (on.expires_ms.unwrap() / 1000 - now()) / 3600;
    assert!((166..=168).contains(&days), "{days} hours");
    let reset = changed(&world, &token, InviteLinkChange::Reset).await;
    assert_ne!(on.url, reset.url);
    let get = async |link: &InviteLink| {
        let response = reqwest::get(join_url(&world, link)).await.unwrap();
        (response.status(), response.text().await.unwrap())
    };
    assert_eq!(get(&on).await.0, StatusCode::NOT_FOUND, "the old address");
    let (status, html) = get(&reset).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Join Acme") && html.contains("acme.studio"));

    let sql = "UPDATE workspaces SET invite_code_expires_at = now() - interval '1 second', \
               name = '<b>Acme'";
    scoped_exec(&world.pool, world.workspace, sql, &[]).await;
    assert_eq!(get(&reset).await.0, StatusCode::NOT_FOUND, "ran out");
    let link: InviteLink = read(&world, &path, &token).await;
    assert_eq!(link.url, None);
    let fresh = changed(&world, &token, InviteLinkChange::On).await;
    assert_ne!(fresh.url, reset.url, "one that ran out stays dead");
    assert!(get(&fresh).await.1.contains("Join &lt;b&gt;Acme"));
    changed(&world, &token, InviteLinkChange::Off).await;
    assert_eq!(get(&fresh).await.0, StatusCode::NOT_FOUND);
    assert_eq!(ask(&join_url(&world, &fresh), "x@acme.studio").await.0, 404);

    let log: Vec<_> = world.audit().await.into_iter().map(|e| e.1).collect();
    for (what, times) in [
        ("Turned on the invite link", 3),
        ("Reset the invite link", 1),
        ("Turned off the invite link", 1),
    ] {
        assert_eq!(log.iter().filter(|w| *w == what).count(), times, "{what}");
    }
}

fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    i64::try_from(since.unwrap().as_secs()).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_public_mail_owner_has_no_invite_link(pool: PgPool) {
    let world = World::new(pool).await;
    let sql = "UPDATE users SET email = 'ada@gmail.com' WHERE id = $1";
    scoped_exec(&world.pool, world.workspace, sql, &[world.owner.as_uuid()]).await;
    let token = session(&world.pool, world.owner).await;
    let refused = put_link(&world, &token, InviteLinkChange::On).await;
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    let off = changed(&world, &token, InviteLinkChange::Off).await;
    assert_eq!((off.url, off.domain), (None, None));
}

#[sqlx::test(migrations = "../../migrations")]
async fn asking_to_join_mails_only_the_company_and_tells_nobody_who_is_in(pool: PgPool) {
    let world = World::new(pool).await;
    world.person("sam", RoleKind::Member).await;
    let sql = "UPDATE users SET email = 'sam@acme.studio' WHERE name = 'sam'";
    scoped_exec(&world.pool, world.workspace, sql, &[]).await;
    let token = session(&world.pool, world.owner).await;
    let (mut owner, _) = world.connect(world.owner).await;
    let link = changed(&world, &token, InviteLinkChange::On).await;
    let url = join_url(&world, &link);

    // The last one is asked for last, so its row coming in means the others were handled.
    let mut answers = Vec::new();
    for email in [
        "sam@acme.studio",
        "ada@acme.studio",
        "eve@evil.example",
        "not an address",
        "",
        " New@Acme.Studio ",
        "new@acme.studio",
        "last@acme.studio",
    ] {
        answers.push(ask(&url, email).await);
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    assert_eq!(answers[0].0, StatusCode::OK);
    assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
    let last = |c: &protocol::Change| matches!(&c.row, Row::Invitation(i) if i.email == "last@acme.studio");
    let seen = owner.changes_until(last).await;
    let rows: Vec<_> = (seen.iter())
        .filter_map(|change| match &change.row {
            Row::Invitation(row) => Some((row.email.as_str(), row.by)),
            _ => None,
        })
        .collect();
    let expected = ["new@acme.studio", "last@acme.studio"];
    assert_eq!(rows, expected.map(|email| (email, None)));
    let (invitations, mails) = invited(&world).await;
    assert_eq!(invitations, expected);
    assert_eq!(mails, expected);
    let entry = (
        "member".to_owned(),
        "new@acme.studio asked to join through the invite link".to_owned(),
    );
    assert!(world.audit().await.contains(&entry));
}

#[sqlx::test(migrations = "../../migrations")]
async fn asking_to_join_is_rate_limited(pool: PgPool) {
    let world = World::new(pool).await;
    let http = reqwest::Client::new();
    let mut last = StatusCode::OK;
    for _ in 0..40 {
        let request = http.post(format!("{}/join/none", world.server.http));
        let request = request.header("x-forwarded-for", "203.0.113.9");
        last = request
            .form(&[("email", "a@b.c")])
            .send()
            .await
            .unwrap()
            .status();
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrations = "../../migrations")]
async fn people_see_and_end_only_their_own_sign_ins(pool: PgPool) {
    let world = World::new(pool).await;
    let mia = world.person("mia", RoleKind::Guest).await;
    let (beta, _) = bootstrap(&world.pool, "bo@beta.studio", "beta", "Beta")
        .await
        .unwrap();
    let join = "INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')";
    scoped_exec(&world.pool, beta, join, &[beta.as_uuid(), mia.as_uuid()]).await;
    let laptop = session(&world.pool, mia).await;
    let phone = session(&world.pool, mia).await;
    let others = session(&world.pool, world.owner).await;
    let name = "UPDATE sessions SET device_name = 'Phone' WHERE access_hash = $1";
    sqlx::query(name)
        .bind(Sha256::digest(phone.as_bytes()).to_vec())
        .execute(&world.pool)
        .await
        .unwrap();
    let ended = "INSERT INTO sessions (id, user_id, access_hash, refresh_hash, \
                     access_expires_at, refresh_expires_at, device_name, revoked_at) \
                 VALUES ($1, $2, sha256('1'), sha256('2'), now(), now() + interval '1 day', 'Old', now()), \
                        ($3, $2, sha256('3'), sha256('4'), now(), now(), 'Expired', NULL)";
    sqlx::query(ended)
        .bind(Uuid::now_v7())
        .bind(mia.as_uuid())
        .bind(Uuid::now_v7())
        .execute(&world.pool)
        .await
        .unwrap();

    let mine: Vec<SessionRow> = read(&world, "/sessions", &laptop).await;
    assert_eq!(mine.len(), 2, "{mine:?}");
    assert_eq!(mine.iter().filter(|row| row.current).count(), 1);
    let row = mine.iter().find(|row| row.device == "Phone").unwrap();
    assert!(!row.current && row.created_ms <= row.last_used_ms);

    let path = format!("/sessions/{}", row.id);
    let end = async |path: &str, token: &str| world.request(Method::DELETE, path, token).await;
    assert_eq!(end(&path, &others).await, StatusCode::NOT_FOUND);
    let nobodys = format!("/sessions/{}", Uuid::now_v7());
    assert_eq!(end(&nobodys, &laptop).await, StatusCode::NOT_FOUND);
    let (mut socket, _) = world.connect_as(&phone).await;
    assert_eq!(end(&path, &laptop).await, StatusCode::NO_CONTENT);
    assert_eq!(socket.close_code().await, Some(CLOSE_POLICY));
    assert_eq!(end(&path, &laptop).await, StatusCode::NOT_FOUND, "twice");
    let status = world.request(Method::GET, "/sessions", &phone).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let left: Vec<SessionRow> = read(&world, "/sessions", &laptop).await;
    assert_eq!(left.len(), 1);
    let entry = ("security".to_owned(), "Signed out of Phone".to_owned());
    for workspace in [world.workspace, beta] {
        let log = audit_of(&world.pool, workspace).await;
        assert_eq!(log.iter().filter(|e| **e == entry).count(), 1);
    }
}

async fn create(world: &World, token: &str, name: &str) -> reqwest::Response {
    let request = reqwest::Client::new()
        .post(format!("{}/workspaces", world.server.http))
        .bearer_auth(token)
        .json(&serde_json::json!({ "name": name }));
    request.send().await.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn anyone_but_guests_makes_a_workspace_they_own(pool: PgPool) {
    let world = World::new(pool).await;
    for (kind, user) in world.people().await {
        let token = session(&world.pool, user).await;
        let response = create(&world, &token, &format!(" {kind:?}'s Lab ")).await;
        if kind == RoleKind::Guest {
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            continue;
        }
        assert_eq!(response.status(), StatusCode::OK, "{kind:?}");
        let made: MyWorkspace = response.json().await.unwrap();
        assert_eq!(made.name, format!("{kind:?}'s Lab"));
        assert_eq!(made.role, domain::WorkspaceRole::Owner);
        let mut client = Client::connect(&world.server, made.id, &token).await;
        let rows = client.hello(0).await.rows;
        assert_eq!(workspace_in(&rows).name, made.name);
        let members = rows.iter().filter(|row| matches!(row, Row::Member(_)));
        assert_eq!(members.count(), 1, "nobody from the other workspace");
        assert_eq!(member_in(&rows, user).role, made.role);
        client.ack(rename("Renamed")).await;
        let refused = open(
            &world.server,
            made.id,
            Some(&session(&world.pool, world.owner).await),
        )
        .await;
        assert_eq!(refused.err(), Some(403), "a tenant of its own");
    }
    let token = session(&world.pool, world.owner).await;
    for bad in ["", "  ", "a\nb", &"x".repeat(101)] {
        assert_eq!(create(&world, &token, bad).await.status(), 400, "{bad:?}");
    }
    let same: MyWorkspace = create(&world, &token, "ACME").await.json().await.unwrap();
    assert!(same.slug.starts_with("acme-"), "{}", same.slug);

    let sql = "UPDATE memberships SET status = 'archived' WHERE user_id = $1";
    let sam = world.person("sam", RoleKind::Member).await;
    scoped_exec(&world.pool, world.workspace, sql, &[sam.as_uuid()]).await;
    let suspended = session(&world.pool, sam).await;
    let status = create(&world, &suspended, "Lab").await.status();
    assert_eq!(status, StatusCode::FORBIDDEN, "active nowhere");
    assert_eq!(create(&world, "none", "Lab").await.status(), 401);
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_owns_more_than_ten_workspaces_even_at_once(pool: PgPool) {
    let world = World::new(pool).await;
    let token = session(&world.pool, world.owner).await;
    let tries = (0..14).map(|_| create(&world, &token, "Lab"));
    let statuses: Vec<_> = futures_util::future::join_all(tries)
        .await
        .iter()
        .map(reqwest::Response::status)
        .collect();
    let made = statuses.iter().filter(|s| **s == StatusCode::OK).count();
    assert_eq!(made, 9, "{statuses:?}");
    let refused = statuses.iter().filter(|s| **s == StatusCode::FORBIDDEN);
    assert_eq!(refused.count(), 5);
}

#[sqlx::test(migrations = "../../migrations")]
async fn no_owner_is_left_without_a_way_to_sign_in(pool: PgPool) {
    let world = World::new(pool).await;
    let google = "INSERT INTO identities (provider, subject, user_id) VALUES ('google', 'ada', $1)";
    scoped_exec(
        &world.pool,
        world.workspace,
        google,
        &[world.owner.as_uuid()],
    )
    .await;

    // A sign-in from before its method was kept does not say which way is its own.
    let older = session(&world.pool, world.owner).await;
    let (mut owner, _) = world.connect_as(&older).await;
    let unknown = owner.reject(security(None, &[Provider::Microsoft])).await;
    assert_eq!(unknown, RejectCode::NotFound);
    owner.ack(security(Some(7), &ALL)).await;

    let admin = world.person("al", RoleKind::Admin).await;
    let token = signed_in(&world.pool, admin, "github").await;
    let (mut admin, _) = world.connect_as(&token).await;
    let locked_out = admin.reject(security(None, &[Provider::GitHub])).await;
    assert_eq!(locked_out, RejectCode::Conflict, "the owner uses Google");
    let both = [Provider::Google, Provider::GitHub];
    admin.ack(security(None, &both)).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_invite_link_stops_asking_at_fifty(pool: PgPool) {
    let world = World::new(pool).await;
    let fill = "INSERT INTO invitations (id, workspace_id, email, role_id, token_hash, expires_at) \
                SELECT gen_random_uuid(), $1, n || '@acme.studio', r.id, sha256(n::text::bytea), \
                       now() + interval '1 day' \
                FROM generate_series(1, 50) n, roles r WHERE r.kind = 'member'";
    scoped_exec(
        &world.pool,
        world.workspace,
        fill,
        &[world.workspace.as_uuid()],
    )
    .await;
    let token = session(&world.pool, world.owner).await;
    let link = changed(&world, &token, InviteLinkChange::On).await;
    ask(&join_url(&world, &link), "one-more@acme.studio").await;
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert_eq!(invited(&world).await.0.len(), 50);
}
