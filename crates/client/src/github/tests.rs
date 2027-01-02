use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    extract::{Path, Query},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};

use super::*;

type Fields = HashMap<String, String>;

/// A stand-in GitHub on this machine; `hooks` records each webhook added.
async fn fake(hooks: Arc<Mutex<Vec<Value>>>) -> GitHub {
    let polls = Arc::new(Mutex::new(0_u32));
    let app = Router::new()
        .route(
            "/login/device/code",
            post(|Form(form): Form<Fields>| async move {
                if form.get("client_id").map(String::as_str) == Some("off") {
                    let said = json!({ "error": "device_flow_disabled" });
                    return (StatusCode::BAD_REQUEST, Json(said));
                }
                assert_eq!(form["scope"], "repo admin:repo_hook");
                (StatusCode::OK, Json(json!({
                    "device_code": "dev-1", "user_code": "ABCD-1234",
                    "verification_uri": "https://github.com/login/device",
                    "interval": 5, "expires_in": 900
                })))
            }),
        )
        .route(
            "/login/oauth/access_token",
            post(move |Form(form): Form<Fields>| {
                let polls = polls.clone();
                async move {
                    assert_eq!(form["device_code"], "dev-1");
                    let mut polls = polls.lock().unwrap();
                    *polls += 1;
                    Json(match *polls {
                        1 => json!({ "error": "authorization_pending" }),
                        2 => json!({ "error": "slow_down", "interval": 10 }),
                        _ => json!({ "access_token": "gho_token", "token_type": "bearer" }),
                    })
                }
            }),
        )
        .route(
            "/user/repos",
            get(|headers: HeaderMap, Query(query): Query<Fields>| async move {
                if headers["authorization"] != "Bearer gho_token" {
                    return Err(StatusCode::UNAUTHORIZED);
                }
                let page: usize = query["page"].parse().unwrap();
                // 100 on the first page, 1 on the second: two requests in all.
                let count = if page == 1 { 100 } else { 1 };
                let repos: Vec<Value> = (0..count)
                    .map(|at| json!({ "full_name": format!("acme/r{page}-{at}"), "private": at == 0 }))
                    .collect();
                Ok(Json(repos))
            }),
        )
        .route(
            "/repos/{owner}/{name}/hooks",
            post(
                move |Path((owner, name)): Path<(String, String)>, Json(body): Json<Value>| {
                    let hooks = hooks.clone();
                    async move {
                        if name == "taken" {
                            let said = json!({ "errors": [{ "message": "Hook already exists on this repository" }] });
                            return Err((StatusCode::UNPROCESSABLE_ENTITY, Json(said)));
                        }
                        hooks
                            .lock()
                            .unwrap()
                            .push(json!({ "repo": format!("{owner}/{name}"), "body": body }));
                        Ok(StatusCode::CREATED)
                    }
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    GitHub::with_bases(&base, &base).unwrap()
}

#[tokio::test]
async fn a_device_sign_in_waits_slows_down_then_gets_a_token() {
    let github = fake(Arc::default()).await;
    let device = github.start("app").await.unwrap();
    assert_eq!(device.user_code, "ABCD-1234");
    assert_eq!(github.poll("app", &device).await.unwrap(), Poll::Pending);
    assert_eq!(
        github.poll("app", &device).await.unwrap(),
        Poll::SlowDown(10)
    );
    assert_eq!(
        github.poll("app", &device).await.unwrap(),
        Poll::Token("gho_token".to_owned())
    );
}

#[tokio::test]
async fn device_sign_in_turned_off_says_how_to_turn_it_on() {
    let github = fake(Arc::default()).await;
    let Err(GitHubError::Refused(said)) = github.start("off").await else {
        panic!("refused");
    };
    assert!(said.contains("Enable Device Flow"), "{said}");
}

#[tokio::test]
async fn repos_come_page_by_page_and_a_bad_token_is_named() {
    let github = fake(Arc::default()).await;
    let repos = github.repos("gho_token").await.unwrap();
    assert_eq!(repos.len(), 101);
    assert!(repos[0].private);
    assert_eq!(repos[100].full_name, "acme/r2-0");
    let error = github.repos("stale").await.unwrap_err();
    assert!(matches!(error, GitHubError::SignedOut), "{error}");
    assert!(
        error.to_string().contains("Connect GitHub again"),
        "{error}"
    );
}

#[tokio::test]
async fn a_webhook_is_added_signed_with_the_secret_or_github_says_why_not() {
    let hooks = Arc::new(Mutex::new(Vec::new()));
    let github = fake(hooks.clone()).await;
    github
        .add_hook(
            "gho_token",
            "acme/web",
            "https://loomis.example/github/r1",
            "s3cret",
        )
        .await
        .unwrap();
    let added = hooks.lock().unwrap()[0].clone();
    assert_eq!(added["repo"], "acme/web");
    assert_eq!(added["body"]["config"]["secret"], "s3cret");
    assert_eq!(added["body"]["config"]["content_type"], "json");
    assert_eq!(added["body"]["events"].as_array().unwrap().len(), 6);
    let Err(GitHubError::Refused(said)) = github
        .add_hook("gho_token", "acme/taken", "https://x", "s")
        .await
    else {
        panic!("refused");
    };
    assert_eq!(said, "Hook already exists on this repository");
}

/// Serves `app` as GitHub on this machine.
async fn serve(app: Router) -> GitHub {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    GitHub::with_bases(&base, &base).unwrap()
}

#[tokio::test]
async fn a_dropped_check_does_not_end_the_sign_in() {
    let polls = Arc::new(Mutex::new(0_u32));
    let github = serve(Router::new().route(
        "/login/oauth/access_token",
        post(move || async move {
            let mut polls = polls.lock().unwrap();
            *polls += 1;
            if *polls == 1 {
                return Err(StatusCode::BAD_GATEWAY);
            }
            Ok(Json(json!({ "access_token": "gho_token" })))
        }),
    ))
    .await;
    let device = Device {
        device_code: "dev-1".into(),
        user_code: "ABCD-1234".into(),
        verification_uri: "https://github.com/login/device".into(),
        interval: 1,
        expires_in: 30,
    };
    assert_eq!(github.wait("app", &device).await.unwrap(), "gho_token");
}

#[tokio::test]
async fn github_refusals_say_the_real_reason() {
    let refuse = |status: StatusCode, name: &'static str, value: &'static str| {
        get(move || async move {
            let said = json!({ "message": "Resource not accessible" });
            (status, [(name, value)], Json(said))
        })
    };
    for (status, name, value, expected) in [
        (403, "retry-after", "120", "Try again in 2 min"),
        (429, "retry-after", "5", "Try again in 1 min"),
        (403, "x-ratelimit-remaining", "0", "too many requests"),
        (
            403,
            "x-github-sso",
            "required; url=https://github.com/orgs/a/sso",
            "single sign-on",
        ),
        (403, "x-other", "1", "Resource not accessible"),
        (404, "x-other", "1", "admin rights"),
        (502, "x-other", "1", "having trouble"),
    ] {
        let status = StatusCode::from_u16(status).unwrap();
        let app = Router::new().route("/user/repos", refuse(status, name, value));
        let said = serve(app).await.repos("t").await.unwrap_err().to_string();
        assert!(said.contains(expected), "{status} {name}: {said}");
    }
}

#[tokio::test]
async fn only_repos_the_person_administers_take_a_webhook() {
    let github = serve(Router::new().route(
        "/user/repos",
        get(|| async {
            Json(json!([
                { "full_name": "acme/mine", "permissions": { "admin": true } },
                { "full_name": "acme/theirs", "permissions": { "admin": false, "push": true } },
            ]))
        }),
    ))
    .await;
    let repos = github.repos("t").await.unwrap();
    let admin: Vec<bool> = repos.iter().map(GitHubRepo::admin).collect();
    assert_eq!(admin, [true, false]);
}

#[tokio::test]
async fn a_repos_webhook_is_found_by_its_address_and_switched() {
    let switched = Arc::new(Mutex::new(Vec::new()));
    let seen = switched.clone();
    let github = serve(
        Router::new()
            .route(
                "/repos/acme/web/hooks",
                get(|| async {
                    Json(json!([
                        { "id": 1, "config": { "url": "https://ci.example/build" } },
                        { "id": 2, "config": {} },
                        { "id": 3, "config": { "url": "https://loomis.example/github/r1" } },
                    ]))
                }),
            )
            .route(
                "/repos/acme/web/hooks/{id}",
                axum::routing::patch(move |Path(id): Path<u64>, Json(body): Json<Value>| {
                    let seen = seen.clone();
                    async move {
                        seen.lock().unwrap().push((id, body));
                        StatusCode::OK
                    }
                }),
            ),
    )
    .await;
    let switch = async |path: &str| github.set_hook("t", "acme/web", path, false).await.unwrap();
    assert!(switch("/github/r1").await);
    assert!(!switch("/github/r2").await, "no such webhook");
    // `config` is never sent: that would drop the secret.
    let sent = json!({ "active": false, "events": EVENTS });
    assert_eq!(*switched.lock().unwrap(), [(3, sent)]);

    // An older Loomis asked for fewer events; asked again, the webhook has them all.
    let renewed = github.renew_hook("t", "acme/web", "/github/r1").await;
    renewed.unwrap();
    let last = switched.lock().unwrap().last().cloned();
    assert_eq!(last, Some((3, json!({ "events": EVENTS }))));
}

/// A repo with two pull requests, two branches and a default branch "trunk".
async fn repo_with_work(made: Arc<Mutex<Vec<Value>>>) -> GitHub {
    let app = Router::new()
        .route(
            "/repos/acme/web",
            get(|| async { Json(json!({ "full_name": "acme/web", "default_branch": "trunk" })) }),
        )
        .route(
            "/repos/acme/web/pulls",
            get(|Query(query): Query<Fields>| async move {
                assert_eq!(query["state"], "all");
                Json(json!([
                    { "number": 48, "title": "Add login", "state": "open", "draft": true },
                    { "number": 47, "title": "Fix menu", "state": "closed", "merged_at": "2026-12-01T00:00:00Z" }
                ]))
            }),
        )
        .route(
            "/repos/acme/web/pulls/{number}",
            get(|Path(number): Path<u64>| async move {
                Json(json!({ "number": number, "title": "Old", "state": "closed", "merged_at": null }))
            }),
        )
        .route(
            "/repos/acme/web/branches",
            get(|| async { Json(json!([{ "name": "trunk" }, { "name": "feat/a" }])) }),
        )
        .route(
            "/repos/acme/web/git/ref/heads/trunk",
            get(|| async { Json(json!({ "object": { "sha": "abc123" } })) }),
        )
        .route(
            "/repos/acme/web/git/refs",
            post(move |Json(body): Json<Value>| {
                let made = made.clone();
                async move {
                    if body["ref"] == "refs/heads/feat/a" {
                        let said = json!({ "message": "Reference already exists" });
                        return Err((StatusCode::UNPROCESSABLE_ENTITY, Json(said)));
                    }
                    made.lock().unwrap().push(body);
                    Ok(StatusCode::CREATED)
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    GitHub::with_bases(&base, &base).unwrap()
}

#[tokio::test]
async fn the_pull_requests_and_branches_of_a_repo_are_listed() {
    let github = repo_with_work(Arc::default()).await;
    let pulls = github.pulls("t", "acme/web").await.unwrap();
    let said: Vec<_> = (pulls.iter())
        .map(|pull| (pull.number, pull.draft, pull.merged(), pull.closed()))
        .collect();
    assert_eq!(said, [(48, true, false, false), (47, false, true, true)]);
    let one = github.pull("t", "acme/web", 9).await.unwrap();
    assert_eq!((one.number, one.merged(), one.closed()), (9, false, true));
    let branches = github.branches("t", "acme/web").await.unwrap();
    assert_eq!(branches, ["trunk", "feat/a"]);
}

#[tokio::test]
async fn a_branch_starts_at_the_tip_of_the_default_branch() {
    let made = Arc::new(Mutex::new(Vec::new()));
    let github = repo_with_work(made.clone()).await;
    assert!(
        github
            .make_branch("t", "acme/web", "web-12-login")
            .await
            .unwrap()
    );
    let sent = json!({ "ref": "refs/heads/web-12-login", "sha": "abc123" });
    assert_eq!(*made.lock().unwrap(), [sent]);
    let new = github.make_branch("t", "acme/web", "feat/a").await.unwrap();
    assert!(!new, "it was there already");
}

#[test]
fn only_this_computer_counts_as_local() {
    for url in [
        "http://127.0.0.1:8080/github/r1",
        "http://LOCALHOST:8080",
        "http://localhost/github/r1",
        "http://[::1]:8080/github/r1",
        "http://[::1]/github/r1",
    ] {
        assert!(super::local_address(url), "{url}");
    }
    for url in [
        "https://localhost.example.com/github/r1",
        "https://127.0.0.1.nip.io",
        "https://loomis.example:8443/github/r1",
    ] {
        assert!(!super::local_address(url), "{url}");
    }
}
