use domain::RingsFrom;

use super::*;
use crate::{LiveKit, bootstrap};

fn hub() -> Hub {
    let secret = "a secret of at least thirty-two characters".to_owned();
    let voice = LiveKit::new(
        "wss://voice.example",
        "http://127.0.0.1:9",
        "k".into(),
        secret,
    );
    Hub::new(None, Some(Arc::new(voice.unwrap())))
}

struct Two {
    pool: PgPool,
    hub: Hub,
    workspace: WorkspaceId,
    ada: UserId,
    eva: UserId,
}

async fn two(pool: PgPool) -> Two {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let eva = UserId::from_uuid(Uuid::now_v7());
    sqlx::query("INSERT INTO users (id, email, name) VALUES ($1, 'eva@example.com', 'eva')")
        .bind(eva.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = db::begin_write(&pool, workspace).await.unwrap();
    sqlx::query("INSERT INTO memberships (workspace_id, user_id, role) VALUES ($1, $2, 'member')")
        .bind(workspace.as_uuid())
        .bind(eva.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    Two {
        pool,
        hub: hub(),
        workspace,
        ada,
        eva,
    }
}

impl Two {
    async fn ring(&self, chosen: Chosen) -> Rung {
        let ask = RingPeople {
            workspace: self.workspace,
            channel: direct_channel(self.ada, self.eva),
            users: vec![self.eva],
            name: None,
        };
        let me = (self.ada, None);
        ring_people(&self.hub, &self.pool, me, &ask, |_, _| chosen)
            .await
            .unwrap_or_else(|_| panic!("refused"))
    }

    async fn rings(&self, user: UserId) -> Rings {
        let mut tx = db::begin_read(&self.pool, self.workspace).await.unwrap();
        rings_of(&mut tx, user).await.unwrap()
    }

    async fn later(&self, ms: i64) {
        let mut tx = db::begin_write(&self.pool, self.workspace).await.unwrap();
        for sql in [
            "UPDATE rings SET at = at - $1, until = until - $1, ended_at = ended_at - $1",
            "UPDATE calls SET began_at = began_at - $1, ended_at = ended_at - $1",
        ] {
            let sql = sql.replace("$1", "make_interval(secs => $1::bigint / 1000.0)");
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .bind(ms)
                .execute(&mut *tx)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
        settle(&self.pool, &self.hub, self.workspace, None)
            .await
            .unwrap();
    }

    async fn count(&self, sql: &'static str) -> i64 {
        let mut tx = db::begin_read(&self.pool, self.workspace).await.unwrap();
        sqlx::query_scalar(sql).fetch_one(&mut *tx).await.unwrap()
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn do_not_disturb_rings_nowhere_and_is_said(pool: PgPool) {
    let two = two(pool).await;
    let until_ms = Some(2_000_000_000_000);
    let quiet = Chosen {
        quiet: true,
        until_ms,
        hidden: false,
    };
    let rung = two.ring(quiet).await;
    assert_eq!(rung.refused, []);
    assert_eq!(rung.rings.going[0].state, RingState::Quiet { until_ms });
    assert_eq!(two.rings(two.eva).await.coming, []);
    let missed = "SELECT count(*) FROM notifications WHERE kind = 'missed_call'";
    assert_eq!(two.count(missed).await, 1, "a missed call at once");
}

/// Whoever appears offline is rung as usual; and if they do not answer nothing tells why.
#[sqlx::test(migrations = "../../migrations")]
async fn who_appears_offline_rings_and_looks_like_anyone(pool: PgPool) {
    let two = two(pool).await;
    let hidden = Chosen {
        hidden: true,
        ..Chosen::default()
    };
    let mut seen = Vec::new();
    for chosen in [Chosen::default(), hidden] {
        let mut told = vec![two.ring(chosen).await.rings];
        assert_eq!(two.rings(two.eva).await.coming.len(), 1);
        for wait in [29_000, 1_500] {
            two.later(wait).await;
            told.push(two.rings(two.ada).await);
        }
        let told = told.into_iter().flat_map(|rings| rings.going);
        seen.push(told.map(|r| (r.state, r.in_call)).collect::<Vec<_>>());
        two.later(120_000).await;
    }
    assert_eq!(seen[0], seen[1]);
    let states: Vec<_> = seen[0].iter().map(|(state, _)| state.clone()).collect();
    let (rings, over) = (RingState::Ringing, RingState::NoAnswer);
    assert_eq!(states, [rings.clone(), rings, over]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_rang_whom_is_forgotten_after_a_day_and_the_line_stays(pool: PgPool) {
    let two = two(pool).await;
    two.ring(Chosen::default()).await;
    two.later(3_600_000).await;
    let purge_all = async || {
        let mut tx = db::begin_write(&two.pool, two.workspace).await.unwrap();
        purge(&mut tx).await.unwrap();
        tx.commit().await.unwrap();
    };
    purge_all().await;
    assert_eq!(two.count("SELECT count(*) FROM rings").await, 1);
    two.later(86_400_000).await;
    purge_all().await;
    assert_eq!(two.count("SELECT count(*) FROM rings").await, 0);
    assert_eq!(two.count("SELECT count(*) FROM calls").await, 1);
}

#[test]
fn whose_calls_ring_is_kept_as_it_was_chosen() {
    for from in [RingsFrom::All, RingsFrom::Shared, RingsFrom::Nobody] {
        assert_eq!(rings_from(rings_from_sql(from)).unwrap(), from);
    }
    assert!(rings_from("everyone").is_err());
}
