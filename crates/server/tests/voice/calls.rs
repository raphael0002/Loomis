//! Ringing over the real server: every row of the table in the plan, with the clock moved in the
//! database.
use domain::{NotificationId, Notify, RingsFrom, SHORT_ANSWERS, direct_channel};
use protocol::{
    AnswerRing, CallRecord, CallState, Change, ChatNoticeKind, MessageEvent, MessageRow, NotRung,
    RingComing, RingGoing, RingPeople, RingState, Rings, Rung, StopRing, WhyNotRung,
};

use super::*;

/// Longer than a ring.
const OVER: i64 = 30_500;

struct One {
    id: UserId,
    token: String,
    app: Client,
}

impl Fixture {
    async fn one(&self, name: &str) -> One {
        let (id, token, app) = self.person(name, "member").await;
        One { id, token, app }
    }

    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        token: &str,
        what: &str,
        body: &impl serde::Serialize,
    ) -> Result<T, u16> {
        let request = reqwest::Client::new()
            .post(format!("{}/calls/{what}", self.server.http))
            .bearer_auth(token)
            .json(body);
        let answer = request.send().await.unwrap();
        match answer.status().as_u16() {
            200 => Ok(answer.json().await.unwrap()),
            refused => Err(refused),
        }
    }

    pub(super) async fn rings(
        &self,
        token: &str,
        channel: ChannelId,
        users: &[UserId],
        name: Option<&str>,
    ) -> Result<Rung, u16> {
        let ask = RingPeople {
            workspace: self.workspace,
            channel,
            users: users.to_vec(),
            name: name.map(Into::into),
        };
        self.post(token, "ring", &ask).await
    }

    pub(super) async fn stops(&self, token: &str, channel: ChannelId) -> Result<Rings, u16> {
        let ask = StopRing {
            workspace: self.workspace,
            channel,
            user: None,
        };
        self.post(token, "stop", &ask).await
    }

    async fn answers(
        &self,
        token: &str,
        channel: ChannelId,
        accept: bool,
        said: &str,
    ) -> Result<Rings, u16> {
        let ask = AnswerRing {
            workspace: self.workspace,
            channel,
            accept,
            said: said.into(),
        };
        self.post(token, "answer", &ask).await
    }

    /// As if it were `ms` later: everything about calls happened that much earlier.
    pub(super) async fn later(&mut self, ms: i64) {
        for sql in [
            "UPDATE rings SET at = at - @, until = until - @, ended_at = ended_at - @",
            "UPDATE calls SET began_at = began_at - @, met_at = met_at - @, \
                 ended_at = ended_at - @",
            "UPDATE call_people SET came_at = came_at - @",
        ] {
            let sql = sql.replace('@', &format!("interval '{ms} milliseconds'"));
            scoped_exec(&self.pool, self.workspace, &sql, &[]).await;
        }
        // Whatever anyone does in a call has the server look at the clock.
        talk(&mut self.owner, None).await;
    }
}

fn state(rings: &Rings) -> Vec<RingState> {
    rings.going.iter().map(|ring| ring.state.clone()).collect()
}

/// What the server says about rings, until it says this.
async fn told(app: &mut Client, right: impl Fn(&Rings) -> bool) -> Rings {
    loop {
        while let Some(message) = app.live.pop_front() {
            if let ServerMessage::Rings(rings) = message
                && right(&rings)
            {
                return rings;
            }
        }
        app.pump().await;
    }
}

async fn comes(app: &mut Client) -> RingComing {
    told(app, |rings| !rings.coming.is_empty()).await.coming[0]
}

async fn goes(app: &mut Client) {
    told(app, |rings| rings.coming.is_empty()).await;
}

async fn went(app: &mut Client, state: RingState) -> RingGoing {
    let rings = told(app, |rings| {
        rings.going.first().is_some_and(|ring| ring.state == state)
    });
    rings.await.going[0].clone()
}

fn call_of(change: &Change) -> Option<&CallRecord> {
    match &change.row {
        Row::Message(row) if row.event == Some(MessageEvent::Call) => row.call.as_deref(),
        _ => None,
    }
}

/// The line about a call once it is in this state.
async fn line(app: &mut Client, state: CallState) -> MessageRow {
    let is = |change: &Change| call_of(change).is_some_and(|call| call.state == state);
    let changes = app.changes_until(is).await;
    match changes.into_iter().rev().find(is).unwrap().row {
        Row::Message(row) => row,
        _ => unreachable!(),
    }
}

/// The next missed call in this person's Inbox.
async fn missed(app: &mut Client) -> NotificationId {
    let is = |change: &Change| matches!(&change.row, Row::ChatNotice(row) if row.kind == ChatNoticeKind::MissedCall);
    let changes = app.changes_until(is).await;
    match changes.into_iter().rev().find(is).unwrap().row {
        Row::ChatNotice(row) => row.id,
        _ => unreachable!(),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_ring_reaches_every_device_and_the_first_answer_ends_it_on_all(pool: PgPool) {
    let f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let mut tablet = f.connect(&eva.token).await;
    // They never wrote to each other.
    let direct = direct_channel(dev.id, eva.id);
    let before = now_ms();
    let rung = f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    assert_eq!(rung.refused, []);
    assert_eq!(state(&rung.rings), [RingState::Ringing]);
    let card = comes(&mut eva.app).await;
    assert_eq!((card.channel, card.by, card.soft), (direct, dev.id, false));
    assert!((before + 29_000..before + 32_000).contains(&card.until_ms));
    assert_eq!(comes(&mut tablet).await, card);
    let runs = line(&mut eva.app, CallState::Runs).await;
    assert_eq!(
        (runs.author, runs.text.as_str()),
        (dev.id, "Started a call")
    );

    f.enter(&dev.token, &mut dev.app, direct).await;
    let start = Instant::now();
    f.answers(&eva.token, direct, true, "").await.unwrap();
    goes(&mut tablet).await;
    assert!(start.elapsed() < Duration::from_secs(1), "within a second");
    went(&mut dev.app, RingState::Accepted).await;
    f.enter(&eva.token, &mut eva.app, direct).await;
    // Another of her devices presses it at the same moment, or this one asks again.
    f.answers(&eva.token, direct, true, "").await.unwrap();
    assert_eq!(f.answers(&eva.token, direct, false, "").await, Err(404));

    let met = |change: &Change| call_of(change).is_some_and(|call| call.met_ms.is_some());
    dev.app.changes_until(met).await;
    talk(&mut dev.app, None).await;
    talk(&mut eva.app, None).await;
    let over = line(&mut dev.app, CallState::Over).await;
    let call = over.call.unwrap();
    assert_eq!(call.people, [dev.id, eva.id]);
    assert!(call.ended_ms >= call.met_ms);
    assert_eq!(over.text, "Call · less than a minute · dev, eva");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_long_call_says_how_long_it_took(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    dev.app.ack(Op::OpenDirect { user: eva.id }).await;
    // Whoever just joins begins the call too.
    f.enter(&dev.token, &mut dev.app, direct).await;
    line(&mut eva.app, CallState::Runs).await;
    f.enter(&eva.token, &mut eva.app, direct).await;
    let met = |change: &Change| call_of(change).is_some_and(|call| call.met_ms.is_some());
    eva.app.changes_until(met).await;
    f.later(24 * 60_000).await;
    talk(&mut dev.app, None).await;
    talk(&mut eva.app, None).await;
    let over = line(&mut eva.app, CallState::Over).await;
    assert_eq!(over.text, "Call · 24 minutes · dev, eva");
    // The next one has a line of its own.
    f.enter(&dev.token, &mut dev.app, direct).await;
    assert_ne!(line(&mut eva.app, CallState::Runs).await.id, over.id);
}

#[sqlx::test(migrations = "../../migrations")]
async fn declining_tells_the_caller_and_says_the_short_answer(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let mut tablet = f.connect(&eva.token).await;
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    comes(&mut tablet).await;
    let said = SHORT_ANSWERS[1];
    let much = "x".repeat(domain::SHORT_ANSWER_MAX + 1);
    assert_eq!(f.answers(&eva.token, direct, false, &much).await, Err(400));
    f.answers(&eva.token, direct, false, said).await.unwrap();
    goes(&mut tablet).await;
    let declined = RingState::Declined { said: said.into() };
    went(&mut dev.app, declined).await;
    let answer = |change: &Change| matches!(&change.row, Row::Message(row) if row.author == eva.id && row.text == said);
    dev.app.changes_until(answer).await;
    // He never came himself: the call ends, and it is no missed call for her.
    f.later(OVER).await;
    line(&mut eva.app, CallState::Missed).await;
    assert!(eva.app.quiet(Duration::from_millis(300)).await);
}

#[sqlx::test(migrations = "../../migrations")]
async fn after_thirty_seconds_it_is_a_missed_call(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    f.enter(&dev.token, &mut dev.app, direct).await;
    comes(&mut eva.app).await;
    f.later(29_000).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let rings = f.stops(&eva.token, direct).await.unwrap();
    assert_eq!(rings.coming.len(), 1, "it still rings");
    f.later(OVER - 29_000).await;
    goes(&mut eva.app).await;
    let first = missed(&mut eva.app).await;
    went(&mut dev.app, RingState::NoAnswer).await;
    assert_eq!(f.answers(&eva.token, direct, true, "").await, Err(404));
    // He rings again from the same call: one entry in her Inbox, on top again.
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    comes(&mut eva.app).await;
    f.later(OVER).await;
    assert_eq!(missed(&mut eva.app).await, first);
    talk(&mut dev.app, None).await;
    let line = line(&mut eva.app, CallState::Missed).await;
    assert_eq!(line.text, "Missed call");
    assert_eq!(line.call.unwrap().people, [dev.id]);
}

/// The time is up without anybody doing anything.
#[sqlx::test(migrations = "../../migrations")]
async fn the_server_ends_a_ring_by_its_own_clock(pool: PgPool) {
    let f = fixture(pool).await;
    let mut dev = f.one("dev").await;
    let mut eva = f.one("eva").await;
    // What was said on connecting is no news.
    eva.app.quiet(Duration::from_millis(300)).await;
    eva.app.live.clear();
    let direct = direct_channel(dev.id, eva.id);
    let start = Instant::now();
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    comes(&mut eva.app).await;
    while start.elapsed() < Duration::from_secs(28) {
        eva.app.quiet(Duration::from_secs(1)).await;
        // It may say again that it rings, as it does on connecting.
        let ended = |m: &ServerMessage| matches!(m, ServerMessage::Rings(r) if r.coming.is_empty());
        assert!(!eva.app.live.iter().any(ended), "{:?}", start.elapsed());
    }
    goes(&mut eva.app).await;
    let took = start.elapsed();
    assert!((29_900..32_000).contains(&took.as_millis()), "{took:?}");
    went(&mut dev.app, RingState::NoAnswer).await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_caller_who_stops_leaves_a_missed_call(pool: PgPool) {
    let f = fixture(pool).await;
    let (dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    comes(&mut eva.app).await;
    let rings = f.stops(&dev.token, direct).await.unwrap();
    assert_eq!(rings.going, []);
    goes(&mut eva.app).await;
    missed(&mut eva.app).await;
    line(&mut eva.app, CallState::Missed).await;
    assert_eq!(f.answers(&eva.token, direct, true, "").await, Err(404));
}

#[sqlx::test(migrations = "../../migrations")]
async fn someone_in_another_call_gets_a_soft_ring(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let other = f.channel(ChannelKind::Public, true, &[]).await;
    f.enter(&eva.token, &mut eva.app, other).await;
    assert_eq!(heard(&mut f.owner).await, (eva.id, Some(other)));
    let direct = direct_channel(dev.id, eva.id);
    let rung = f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    assert!(rung.rings.going[0].in_call, "In another call");
    assert!(comes(&mut eva.app).await.soft);
    f.answers(&eva.token, direct, true, "").await.unwrap();
    went(&mut dev.app, RingState::Accepted).await;
    f.enter(&eva.token, &mut eva.app, direct).await;
    goes(&mut eva.app).await;
}

/// Not reachable, silenced for this conversation, for everyone, or muted: the caller sees and
/// hears the same at the same moments.
#[sqlx::test(migrations = "../../migrations")]
async fn a_silenced_caller_cannot_tell(pool: PgPool) {
    let mut f = fixture(pool).await;
    let mut dev = f.one("dev").await;
    let mut seen = Vec::new();
    for how in ["", "gone", "nobody", "here", "shared", "muted", "nothing"] {
        let mut eva = f.one(&format!("eva-{how}")).await;
        let direct = direct_channel(dev.id, eva.id);
        dev.app.ack(Op::OpenDirect { user: eva.id }).await;
        let op = match how {
            "nobody" => Some(Op::SetRingsFrom {
                from: RingsFrom::Nobody,
            }),
            // Nobody else has a channel here.
            "shared" => Some(Op::SetRingsFrom {
                from: RingsFrom::Shared,
            }),
            "here" => Some(Op::SetChannelRings {
                channel: direct,
                on: false,
            }),
            "muted" => Some(Op::MuteChannel {
                channel: direct,
                until_ms: Some(now_ms() + 3_600_000),
            }),
            "nothing" => Some(Op::SetChannelNotify {
                channel: direct,
                notify: Notify::Nothing,
            }),
            _ => None,
        };
        let silenced = op.is_some();
        if let Some(op) = op {
            eva.app.ack(op).await;
        }
        if how == "gone" {
            eva.app = f.connect(&dev.token).await;
        }
        dev.app.quiet(Duration::from_millis(200)).await;
        dev.app.live.clear();
        dev.app.inbox.clear();
        let mine = |mut rings: Rings| {
            rings.going.retain(|ring| ring.channel == direct);
            rings.going
        };
        let at = |ring: &RingGoing| (ring.state.clone(), ring.in_call);
        let rung = f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
        let now = rung.rings.now_ms;
        let mut view = Vec::new();
        for ring in mine(rung.rings) {
            view.push(at(&ring));
            assert!((29_000..=30_000).contains(&(ring.until_ms - now)), "{how}");
        }
        if silenced {
            let rings = f.stops(&eva.token, direct).await.unwrap();
            assert_eq!(rings.coming, [], "{how}");
        }
        f.later(15_000).await;
        view.extend(
            mine(f.stops(&dev.token, new_channel()).await.unwrap())
                .iter()
                .map(at),
        );
        f.later(OVER - 15_000).await;
        let ended = told(&mut dev.app, |rings| {
            let mut going = rings.going.iter();
            going.any(|ring| ring.channel == direct && ring.state == RingState::NoAnswer)
        });
        view.extend(mine(ended.await).iter().map(at));
        view.extend(
            mine(f.stops(&dev.token, new_channel()).await.unwrap())
                .iter()
                .map(at),
        );
        // And every row that came about it, in order.
        let missed_line =
            |change: &Change| call_of(change).is_some_and(|call| call.state == CallState::Missed);
        let rows: Vec<String> = (dev.app.changes_until(missed_line).await.iter())
            .filter_map(|change| match &change.row {
                Row::Message(row) if row.channel == direct => {
                    Some(format!("{:?} {}", row.event, row.text))
                }
                Row::Message(_) | Row::Channel(_) | Row::ChannelMember(_) => None,
                other => Some(format!("{other:?}")),
            })
            .collect();
        println!("{how}: {view:?} {rows:?}");
        seen.push((view, rows));
        // For her it is a missed call all the same.
        if how != "gone" {
            missed(&mut eva.app).await;
        }
    }
    for other in &seen[1..] {
        assert_eq!(*other, seen[0]);
    }
    assert_eq!(seen[0].0.len(), 4);
    assert_eq!(seen[0].1.len(), 2, "it began, and nobody came");
}

fn new_channel() -> ChannelId {
    ChannelId::from_uuid(Uuid::now_v7())
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_shares_a_channel_rings_those_who_want_that(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    f.channel(ChannelKind::Private, false, &[dev.id, eva.id])
        .await;
    let from = RingsFrom::Shared;
    eva.app.ack(Op::SetRingsFrom { from }).await;
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    comes(&mut eva.app).await;
    // Only she learns what she chose, on every device.
    let mut again = Client::connect(&f.server, f.workspace, &eva.token).await;
    let hers = |rows: Vec<Row>| {
        let mut chosen = rows.into_iter().filter_map(|row| match row {
            Row::RingsFrom(row) => Some((row.user, row.from)),
            _ => None,
        });
        (chosen.next(), chosen.next())
    };
    assert_eq!(
        hers(again.hello(0).await.rows),
        (Some((eva.id, from)), None)
    );
    // A channel the caller made just now counts for nothing.
    let mut gil = f.one("gil").await;
    let bait = ChannelId::from_uuid(Uuid::now_v7());
    let made = create(bait, ChannelKind::Private, false, &[eva.id]);
    gil.app.ack(made).await;
    eva.app.live.clear();
    let direct = direct_channel(gil.id, eva.id);
    f.rings(&gil.token, direct, &[eva.id], None).await.unwrap();
    while !eva.app.quiet(Duration::from_millis(300)).await {
        eva.app.inbox.clear();
    }
    let rang = |message: &ServerMessage| match message {
        ServerMessage::Rings(rings) => rings.coming.iter().any(|ring| ring.by == gil.id),
        _ => false,
    };
    assert!(!eva.app.live.iter().any(rang), "{:?}", eva.app.live);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_loses_access_meanwhile_does_not_ring_any_more(pool: PgPool) {
    let mut f = fixture(pool).await;
    let mut eva = f.one("eva").await;
    let room = f.channel(ChannelKind::Private, true, &[eva.id]).await;
    f.rings(&f.adas, room, &[eva.id], None).await.unwrap();
    comes(&mut eva.app).await;
    let start = Instant::now();
    let out = Op::SetChannelMember {
        channel: room,
        user: eva.id,
        on: false,
    };
    f.owner.ack(out).await;
    goes(&mut eva.app).await;
    assert!(start.elapsed() < Duration::from_secs(1));
    assert_eq!(f.answers(&eva.token, room, true, "").await, Err(404));
    let notice = |change: &Change| matches!(change.row, Row::ChatNotice(_));
    eva.app.quiet(Duration::from_millis(300)).await;
    let news = eva.app.inbox.iter().any(|message| match message {
        ServerMessage::Delta { changes, .. } => changes.iter().any(notice),
        _ => false,
    });
    assert!(!news, "nor is it a missed call");
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_who_call_each_other_are_in_one_call(pool: PgPool) {
    let f = fixture(pool).await;
    let (dev, eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    let (his, hers) = ([eva.id], [dev.id]);
    let (one, two) = tokio::join!(
        f.rings(&dev.token, direct, &his, None),
        f.rings(&eva.token, direct, &hers, None),
    );
    let (one, two) = (one.unwrap(), two.unwrap());
    // Whoever came second is told that the other is there: they just join.
    let mut refused = one.refused;
    refused.extend(two.refused);
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].why, WhyNotRung::InThisCall);
    let calls: i64 = {
        let mut tx = f.pool.begin().await.unwrap();
        sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
            .bind(f.workspace.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query_scalar("SELECT count(*) FROM calls")
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    };
    assert_eq!(calls, 1);
    for token in [&dev.token, &eva.token] {
        let rings = f.stops(token, new_channel()).await.unwrap();
        assert_eq!(rings.coming, []);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_restarted_server_ends_what_still_rang(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    f.running.abort();
    let (server, _running) = start_with(f.pool.clone(), Some(livekit(&f.api))).await;
    f.server = server;
    // It goes on ringing with whoever connects again.
    let mut phone = f.connect(&eva.token).await;
    comes(&mut phone).await;
    f.owner = f.connect(&f.adas).await;
    f.later(OVER).await;
    missed(&mut phone).await;
    let rings = f.stops(&dev.token, new_channel()).await.unwrap();
    assert_eq!(state(&rings), [RingState::NoAnswer]);
}

/// The same, but the time was up before the new server ran.
#[sqlx::test(migrations = "../../migrations")]
async fn a_restarted_server_finds_what_is_long_over(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    f.running.abort();
    tokio::time::sleep(Duration::from_millis(100)).await;
    scoped_exec(
        &f.pool,
        f.workspace,
        "UPDATE rings SET at = at - interval '1 hour', until = until - interval '1 hour'",
        &[],
    )
    .await;
    let (server, _running) = start_with(f.pool.clone(), Some(livekit(&f.api))).await;
    f.server = server;
    let start = Instant::now();
    loop {
        let mut again = Client::connect(&f.server, f.workspace, &eva.token).await;
        let rows = again.hello(0).await.rows;
        if rows.iter().any(
            |row| matches!(row, Row::ChatNotice(row) if row.kind == ChatNoticeKind::MissedCall),
        ) {
            break;
        }
        assert!(start.elapsed() < SOON);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn three_rings_and_then_a_pause(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    let ring = async |f: &Fixture| f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    for _ in 0..3 {
        assert_eq!(ring(&f).await.refused, []);
        f.stops(&dev.token, direct).await.unwrap();
        f.later(10_000).await;
    }
    let refused = ring(&f).await.refused;
    let [
        NotRung {
            user,
            why: WhyNotRung::TooOften { again_ms },
        },
    ] = refused[..]
    else {
        panic!("{refused:?}")
    };
    assert_eq!(user, eva.id);
    let wait = again_ms - now_ms();
    assert!((280_000..=300_000).contains(&wait), "{wait}");
    f.later(wait - 5_000).await;
    assert_eq!(ring(&f).await.refused.len(), 1);
    f.later(6_000).await;
    assert_eq!(ring(&f).await.refused, []);
}

#[sqlx::test(migrations = "../../migrations")]
async fn calling_people_makes_their_channel_and_more_can_be_invited(pool: PgPool) {
    let f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let mut gus = f.one("gus").await;
    let room = new_channel();
    let users = [eva.id, gus.id];
    let rung = f.rings(&dev.token, room, &users, Some("Standup")).await;
    assert_eq!(rung.unwrap().rings.going.len(), 2);
    let made = |change: &Change| {
        matches!(&change.row, Row::Channel(row)
            if row.id == room && row.voice && row.kind == ChannelKind::Private && row.name == "standup")
    };
    eva.app.changes_until(made).await;
    comes(&mut eva.app).await;
    comes(&mut gus.app).await;
    f.enter(&dev.token, &mut dev.app, room).await;
    f.answers(&eva.token, room, true, "").await.unwrap();
    f.enter(&eva.token, &mut eva.app, room).await;
    f.answers(&gus.token, room, false, "").await.unwrap();
    // Whoever is there is not rung; whoever may not read it cannot be.
    let mut hal = f.one("hal").await;
    let users = [eva.id, hal.id];
    let rung = f.rings(&dev.token, room, &users, None).await.unwrap();
    let why: Vec<_> = rung.refused.iter().map(|no| (no.user, no.why)).collect();
    assert_eq!(
        why,
        [
            (eva.id, WhyNotRung::InThisCall),
            (hal.id, WhyNotRung::NotInChannel)
        ]
    );
    let add = Op::SetChannelMember {
        channel: room,
        user: hal.id,
        on: true,
    };
    dev.app.ack(add).await;
    f.rings(&dev.token, room, &[hal.id], None).await.unwrap();
    assert_eq!(comes(&mut hal.app).await.channel, room);
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_cannot_ring(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (dev, eva) = (f.one("dev").await, f.one("eva").await);
    let text = f.channel(ChannelKind::Public, false, &[]).await;
    let private = f.channel(ChannelKind::Private, true, &[]).await;
    let voice = f.channel(ChannelKind::Public, true, &[]).await;
    f.owner.ack(Op::OpenDirect { user: eva.id }).await;
    let ring = async |channel, users: &[UserId]| {
        f.rings(&dev.token, channel, users, None)
            .await
            .map(|rung| rung.refused.len())
    };
    assert_eq!(ring(text, &[eva.id]).await, Err(404), "no calls there");
    assert_eq!(ring(private, &[eva.id]).await, Err(404), "cannot see it");
    assert_eq!(ring(new_channel(), &[eva.id]).await, Err(404));
    assert_eq!(ring(voice, &[]).await, Err(400));
    assert_eq!(ring(voice, &[dev.id]).await, Err(400), "oneself");
    let many: Vec<UserId> = (0..25).map(|_| UserId::from_uuid(Uuid::now_v7())).collect();
    assert_eq!(ring(voice, &many).await, Err(400));
    assert_eq!(ring(voice, &many[..1]).await, Ok(1), "nobody known");
    assert_eq!(ring(voice, &[eva.id]).await, Ok(0));
    // The direct channel of two others.
    let others = direct_channel(f.ada, eva.id);
    assert_eq!(ring(others, &[eva.id]).await, Err(404));
    // Someone out of the workspace.
    let (gus, guss, _g) = f.person("gus", "member").await;
    let ban = Op::BanFromWorkspace {
        user: gus,
        on: true,
        until_ms: None,
        reason: String::new(),
    };
    f.owner.ack(ban).await;
    assert!(f.rings(&guss, voice, &[eva.id], None).await.is_err());
    let rung = f.rings(&dev.token, voice, &[gus], None).await.unwrap();
    assert_eq!(rung.refused[0].why, WhyNotRung::NotInChannel);
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_livekit_nobody_rings(pool: PgPool) {
    let (workspace, ada) = bootstrap(&pool, "ada@example.com", "acme", "Acme")
        .await
        .unwrap();
    let eva = member(&pool, workspace, "eva", "member").await;
    let token = session(&pool, ada).await;
    let server = common::start(pool).await;
    let ask = RingPeople {
        workspace,
        channel: direct_channel(ada, eva),
        users: vec![eva],
        name: None,
    };
    let request = reqwest::Client::new()
        .post(format!("{}/calls/ring", server.http))
        .bearer_auth(token)
        .json(&ask);
    assert_eq!(request.send().await.unwrap().status().as_u16(), 503);
}

/// People come back after a restart: the call goes on in the same line, and ends when they leave.
#[sqlx::test(migrations = "../../migrations")]
async fn a_call_outlives_a_restart_and_still_ends(pool: PgPool) {
    let mut f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    dev.app.ack(Op::OpenDirect { user: eva.id }).await;
    f.enter(&dev.token, &mut dev.app, direct).await;
    f.enter(&eva.token, &mut eva.app, direct).await;
    let met = |change: &Change| call_of(change).is_some_and(|call| call.met_ms.is_some());
    eva.app.changes_until(met).await;
    f.running.abort();
    drop((dev.app, eva.app));
    // As in earnest, there is time to connect again before the third look takes them out.
    let again = livekit(&f.api).looking_every(LOOK * 10);
    let (server, _running) = start_with(f.pool.clone(), Some(again)).await;
    f.server = server;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (mut app, mut hers) = (f.connect(&dev.token).await, f.connect(&eva.token).await);
    talk(&mut app, Some(direct)).await;
    talk(&mut hers, Some(direct)).await;
    let over = |app: &mut Client| {
        let ended = |change: &Change| call_of(change).is_some_and(|call| call.ended_ms.is_some());
        app.inbox.iter().any(|message| {
            matches!(message, ServerMessage::Delta { changes, .. } if changes.iter().any(ended))
        })
    };
    tokio::time::sleep(Duration::from_secs(1)).await;
    app.quiet(Duration::from_millis(100)).await;
    assert!(!over(&mut app));
    talk(&mut app, None).await;
    talk(&mut hers, None).await;
    let over = line(&mut hers, CallState::Over).await;
    // They came over two connections, in either order.
    let people: std::collections::HashSet<UserId> = over.call.unwrap().people.into_iter().collect();
    assert_eq!(people, std::collections::HashSet::from([dev.id, eva.id]));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_caller_who_leaves_rings_nobody_any_more(pool: PgPool) {
    let f = fixture(pool).await;
    let (mut dev, mut eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    f.enter(&dev.token, &mut dev.app, direct).await;
    comes(&mut eva.app).await;
    let counted = |change: &Change| call_of(change).is_some_and(|call| !call.people.is_empty());
    // Nobody comes and goes before the server has looked.
    tokio::time::sleep(Duration::from_millis(500)).await;
    talk(&mut dev.app, None).await;
    let start = Instant::now();
    goes(&mut eva.app).await;
    assert!(start.elapsed() < Duration::from_secs(1));
    missed(&mut eva.app).await;
    dev.app.changes_until(counted).await;
}

/// The caller may not clear away that they called.
#[sqlx::test(migrations = "../../migrations")]
async fn the_line_of_a_call_cannot_be_deleted(pool: PgPool) {
    let f = fixture(pool).await;
    let (mut dev, eva) = (f.one("dev").await, f.one("eva").await);
    let direct = direct_channel(dev.id, eva.id);
    f.rings(&dev.token, direct, &[eva.id], None).await.unwrap();
    f.stops(&dev.token, direct).await.unwrap();
    let id = line(&mut dev.app, CallState::Missed).await.id;
    let gone = Op::DeleteMessage { id, deleted: true };
    let refused = dev.app.reject(gone).await;
    assert_eq!(refused, protocol::RejectCode::Forbidden);
}

#[sqlx::test(migrations = "../../migrations")]
async fn twenty_four_ring_at_once_and_asking_twice_changes_nothing(pool: PgPool) {
    let mut f = fixture(pool).await;
    let dev = f.one("dev").await;
    let mut all = Vec::new();
    for n in 0..25 {
        all.push(member(&f.pool, f.workspace, &format!("m{n}"), "member").await);
    }
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    for _ in 0..2 {
        let rung = f.rings(&dev.token, room, &all[..24], None).await.unwrap();
        assert_eq!((rung.rings.going.len(), rung.refused.len()), (24, 0));
    }
    assert!(matches!(
        f.rings(&dev.token, room, &all[24..], None).await,
        Err(400)
    ));
    // Somebody who is no member gets nowhere, wherever they ask.
    let stranger = Uuid::now_v7();
    sqlx::query("INSERT INTO users (id, email, name) VALUES ($1, 'x@example.com', 'x')")
        .bind(stranger)
        .execute(&f.pool)
        .await
        .unwrap();
    let token = session(&f.pool, UserId::from_uuid(stranger)).await;
    assert!(f.stops(&token, room).await.is_err());
    assert!(f.answers(&token, room, true, "").await.is_err());
    assert!(f.rings(&token, room, &all[..1], None).await.is_err());
}
