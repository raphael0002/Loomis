use super::*;

#[test]
fn a_database_on_another_network_is_told_apart() {
    for near in [
        "localhost",
        "postgres",
        "/var/run/postgresql",
        "127.0.0.1",
        "10.0.0.5",
        "[::1]",
        "fd00::2",
    ] {
        assert!(!elsewhere(near), "{near}");
    }
    for far in ["db.example.com", "140.245.4.106", "2a01:4f8::1"] {
        assert!(elsewhere(far), "{far}");
    }
}

#[test]
fn only_errors_a_retry_can_clear_are_retried() {
    let missing = DbError::from(sqlx::Error::RowNotFound);
    assert!(missing.permanent(), "the row will not come back");
    let unreadable = DbError::from(sqlx::Error::Decode("bad".into()));
    assert!(unreadable.permanent());
    assert!(!DbError::from(sqlx::Error::PoolTimedOut).permanent());
    assert!(!DbError::from(sqlx::Error::WorkerCrashed).permanent());
}

#[sqlx::test(migrations = "../../migrations")]
async fn writes_that_wait_leave_the_connections_to_others(pool: PgPool) {
    let (workspace, _) = crate::bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let small = PgPoolOptions::new()
        .max_connections(3)
        .acquire_timeout(Duration::from_secs(2))
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    let holds = begin_write(&small, workspace).await.unwrap();
    let waiting: Vec<_> = (0..12)
        .map(|_| {
            let small = small.clone();
            tokio::spawn(async move {
                begin_write(&small, workspace)
                    .await?
                    .commit()
                    .await
                    .map_err(DbError::from)
            })
        })
        .collect();
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        sqlx::query("SELECT 1")
            .execute(&small)
            .await
            .expect("others have no connection");
    }
    holds.commit().await.unwrap();
    for one in waiting {
        one.await.unwrap().unwrap();
    }
    let _holds = begin_write(&small, workspace).await.unwrap();
    let late = begin_write(&small, workspace).await;
    assert!(matches!(late, Err(DbError::Busy)));
    assert!(!DbError::Busy.permanent());
}
