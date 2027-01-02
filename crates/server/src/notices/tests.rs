use super::*;
use crate::bootstrap;

async fn waiting_mail(pool: &PgPool, workspace: WorkspaceId) -> i64 {
    let mut tx = db::begin_read(pool, workspace).await.unwrap();
    sqlx::query_scalar("SELECT count(*) FROM mail_outbox")
        .fetch_one(&mut *tx)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_is_emailed_while_active_in_the_app(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let mut tx = db::begin_write(&pool, workspace).await.unwrap();
    let monday = Day::from_ymd(2026, 7, 6).unwrap();
    sqlx::query(
        "INSERT INTO week_approvals (workspace_id, user_id, week_start, status) \
         VALUES ($1, $2, '2026-07-06', 'submitted')",
    )
    .bind(workspace.as_uuid())
    .bind(ada.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    add_week(&mut tx, workspace, ada, "week_approved", (ada, monday), ada)
        .await
        .unwrap();
    sqlx::query("UPDATE notifications SET mail_at = now()")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let active = HashSet::from([ada]);
    mail(&pool, workspace, None).await.unwrap();
    assert_eq!(waiting_mail(&pool, workspace).await, 0, "just started");
    mail(&pool, workspace, Some(&active)).await.unwrap();
    assert_eq!(waiting_mail(&pool, workspace).await, 0);
    // It still waits, and goes out once they are away.
    mail(&pool, workspace, Some(&HashSet::new())).await.unwrap();
    assert_eq!(waiting_mail(&pool, workspace).await, 1);
}

#[test]
fn one_update_is_its_own_subject_and_many_are_counted() {
    let place = (WorkspaceId::from_uuid(Uuid::nil()), "Acme");
    let item = |line: &str| Item {
        group: MailGroup::Tasks,
        due: true,
        line: line.into(),
        title: "Login".into(),
        text: "a < b".into(),
        link: "https://example.com/open/WEB-1".into(),
        channel: None,
        project: None,
        money: None,
        decides: None,
    };
    let (subject, text, html) = letter(&[item("Dana moved WEB-1 to Done")], place, "https://off");
    assert_eq!(subject, "Dana moved WEB-1 to Done: Login");
    assert!(text.contains("a < b") && html.contains("a &lt; b"));
    assert!(html.contains("Open in Loomis") && html.contains("https://off"));
    assert!(text.contains("https://example.com/open/WEB-1") && text.contains("https://off"));

    let many: Vec<Item> = (0..12).map(|n| item(&format!("Line {n}."))).collect();
    let (subject, text, html) = letter(&many, place, "https://off");
    assert_eq!(subject, "12 updates in Acme");
    assert!(text.contains("Line 9.") && !text.contains("Line 10."));
    assert!(html.contains("And 2 more in your notifications.") && html.contains("/inbox"));
}
