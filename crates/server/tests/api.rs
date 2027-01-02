#![allow(
    clippy::unwrap_used,
    reason = "integration-test helpers; clippy only exempts #[test] fns"
)]
mod common;

use common::{issue_op, session, state_in, with_project};
use domain::{IssueId, StatusCategory};
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Deserialize)]
struct MadeToken {
    id: Uuid,
    token: String,
}

#[derive(Deserialize)]
struct ApiIssue {
    id: Uuid,
    key: String,
    title: String,
    priority: String,
    state_category: String,
    labels: Vec<String>,
}

const JSON: &str = "application/json";

#[sqlx::test(migrations = "../../migrations")]
async fn the_api_lists_makes_and_changes_issues_with_tokens(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut sync, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let issue = IssueId::from_uuid(Uuid::now_v7());
    sync.ack(issue_op(issue, project, todo, "Login")).await;
    let session = session(&pool, owner).await;
    let http = reqwest::Client::new();
    let base = &server.http;
    let issues_url = format!("{base}/api/v1/workspaces/{workspace}/issues");

    // No token, no data.
    let refused = http.get(&issues_url).send().await.unwrap();
    assert_eq!(refused.status(), 401);

    // The session works as a bearer token too.
    let listed: Vec<ApiIssue> = http
        .get(&issues_url)
        .bearer_auth(&session)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].key.as_str(), listed[0].title.as_str()),
        ("WEB-1", "Login")
    );

    // A made token reads the same, and is the only time its secret is shown.
    let made: MadeToken = http
        .post(format!("{base}/api/v1/tokens"))
        .bearer_auth(&session)
        .body(format!(r#"{{"workspace":"{workspace}","name":"cli"}}"#))
        .header("content-type", JSON)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(made.token.starts_with("lm_"), "{}", made.token);

    let created: ApiIssue = http
        .post(&issues_url)
        .bearer_auth(&made.token)
        .body(format!(
            r#"{{"project":"{project}","title":"From the API"}}"#
        ))
        .header("content-type", JSON)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(created.key, "WEB-2");
    // An open app hears of it at once.
    let made_id = IssueId::from_uuid(created.id);
    sync.changes_until(common::is_issue(made_id)).await;
    assert_eq!(created.priority, "None");

    let changed: ApiIssue = http
        .patch(format!(
            "{base}/api/v1/workspaces/{workspace}/issues/{}",
            created.id
        ))
        .bearer_auth(&made.token)
        .body(r#"{"title":"Renamed","priority":"High"}"#)
        .header("content-type", JSON)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        (changed.title.as_str(), changed.priority.as_str()),
        ("Renamed", "High")
    );

    // An import reads an export once: the same file again makes nothing new.
    let export = "Issue key,Summary,Status,Priority,Assignee Email,Labels,Story Points\n\
                  WEB-90,Imported one,Done,High,ada@example.com,imported,2\n\
                  WEB-91,Imported two,To Do,Low,,\n";
    for (expected_made, expected_kept) in [(2, 0), (0, 2)] {
        let done: serde_json::Value = http
            .post(format!(
                "{base}/api/v1/workspaces/{workspace}/projects/{project}/import"
            ))
            .bearer_auth(&made.token)
            .body(format!(r#"{{"format":"jira","csv":{export:?}}}"#))
            .header("content-type", JSON)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            (done["made"].as_u64(), done["kept"].as_u64()),
            (Some(expected_made), Some(expected_kept))
        );
    }
    let issues: Vec<ApiIssue> = http
        .get(&issues_url)
        .bearer_auth(&made.token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(issues.len(), 4, "two made by the API, two imported");
    let imported = issues
        .iter()
        .find(|issue| issue.title == "Imported one")
        .unwrap();
    assert_eq!(imported.priority, "High");
    assert_eq!(imported.labels.len(), 1);
    assert_eq!(imported.state_category, "Done");
    let imported = IssueId::from_uuid(imported.id);
    sync.changes_until(common::is_issue(imported)).await;

    // Revoked, the token signs nothing.
    let revoked = http
        .delete(format!("{base}/api/v1/tokens/{}", made.id))
        .bearer_auth(&session)
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), 204);
    let refused = http
        .get(&issues_url)
        .bearer_auth(&made.token)
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 401);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_long_list_comes_whole_and_in_order(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (mut sync, project, states) = with_project(&server, &pool, workspace, owner).await;
    let todo = state_in(&states, StatusCategory::Todo).id;
    let first = IssueId::from_uuid(Uuid::now_v7());
    sync.ack(issue_op(first, project, todo, "Task 1")).await;
    // More than are read at once, some of them long.
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO issues (id, workspace_id, project_id, number, title, description_md, state_id,
             type, priority, creator_id, sort_key)
         SELECT gen_random_uuid(), workspace_id, project_id, n, 'Task ' || n,
             CASE WHEN n % 100 = 0 THEN repeat('x', 200000) ELSE '' END, state_id, type, priority,
             creator_id, sort_key
         FROM issues, generate_series(2, 1100) n WHERE id = $1",
    )
    .bind(first.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let url = format!("{}/api/v1/workspaces/{workspace}/issues", server.http);
    let session = session(&pool, owner).await;
    let ask = async |url: &str| {
        let http = reqwest::Client::new();
        http.get(url).bearer_auth(&session).send().await.unwrap()
    };
    let answer = ask(&url).await;
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.headers()["content-type"], JSON);
    assert_eq!(
        answer.content_length(),
        None,
        "made whole before it was sent"
    );
    let listed: Vec<serde_json::Value> = answer.json().await.unwrap();
    let keys: Vec<_> = listed
        .iter()
        .map(|one| one["key"].as_str().unwrap())
        .collect();
    let wanted: Vec<_> = (1..=1100).map(|n| format!("WEB-{n}")).collect();
    assert_eq!(keys, wanted);
    let long = listed[99]["description"].as_str().unwrap();
    assert_eq!(long.len(), 200_000);

    let id = first.as_uuid();
    let one: serde_json::Value = ask(&format!("{url}/{id}")).await.json().await.unwrap();
    assert_eq!(one["key"], "WEB-1");
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let archived = sqlx::query("UPDATE projects SET archived_at = now()")
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(archived.rows_affected(), 1);
    tx.commit().await.unwrap();
    let none: serde_json::Value = ask(&url).await.json().await.unwrap();
    assert_eq!(none, serde_json::json!([]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_large_import_lets_others_write_in_between(pool: PgPool) {
    let (workspace, owner) = server::bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let server = common::start(pool.clone()).await;
    let (_sync, project, _) = with_project(&server, &pool, workspace, owner).await;
    let url = format!(
        "{}/api/v1/workspaces/{workspace}/projects/{project}/import",
        server.http
    );
    let session = session(&pool, owner).await;
    let rows: Vec<String> = (1..=450).map(|n| format!("Row {n}")).collect();
    let rows = rows.join("\n");
    let body = serde_json::json!({ "format": "csv", "csv": format!("title\n{rows}") });
    for (made, kept) in [(450, 0), (0, 450)] {
        let done: serde_json::Value = reqwest::Client::new()
            .post(&url)
            .bearer_auth(&session)
            .json(&body)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(done, serde_json::json!({ "made": made, "kept": kept }));
    }
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let writes: i64 = sqlx::query_scalar("SELECT count(DISTINCT xmin::text) FROM imported_issues")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert!(writes >= 3, "{writes}");
}
