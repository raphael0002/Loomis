//! Screens and cameras in a call: who may, how many, and what a changed app cannot do about it.
use domain::{Show, Shows};
use protocol::ShowInCall;

use super::*;

const SCREEN: &str = "SCREEN_SHARE";
const CAMERA: &str = "CAMERA";

impl Fixture {
    fn asks(
        &self,
        token: &str,
        channel: ChannelId,
        show: Show,
        on: bool,
    ) -> reqwest::RequestBuilder {
        reqwest::Client::new()
            .post(format!("{}/voice/show", self.server.http))
            .bearer_auth(token)
            .json(&ShowInCall {
                workspace: self.workspace,
                channel,
                show,
                on,
            })
    }

    /// Asks to show something, or says that it is over; the answer's status.
    async fn show(&self, token: &str, channel: ChannelId, show: Show, on: bool) -> u16 {
        let request = self.asks(token, channel, show, on);
        request.send().await.unwrap().status().as_u16()
    }
}

impl Stage {
    fn may_send(&self, user: UserId, source: &str) -> bool {
        let sources = self.sources.lock().unwrap();
        let sources = sources.get(&user.to_string());
        sources.is_some_and(|sources| sources.iter().any(|one| one == source))
    }

    /// A changed app comes back with a pass `LiveKit` renewed while it could show this.
    fn cheat(&self, user: UserId, source: &str) {
        let mut sources = self.sources.lock().unwrap();
        let sources = sources.entry(user.to_string()).or_default();
        sources.push(source.to_owned());
    }

    async fn until_sent(&self, user: UserId, source: &str, may: bool) {
        let start = Instant::now();
        while self.may_send(user, source) != may {
            assert!(start.elapsed() < SOON, "{source} should be {may}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// The next news about what someone shows.
async fn shows(client: &mut Client, user: UserId) -> Shows {
    loop {
        let now = how(client).await;
        if now.user == user {
            return now.shows;
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn showing_is_asked_for_and_everyone_sees_it(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    assert_eq!(
        f.show(&devs, room, Show::Screen, true).await,
        404,
        "not in it"
    );
    f.enter(&devs, &mut dev_app, room).await;
    assert!(!f.stage.may_send(dev, SCREEN), "not by the pass");
    settle(&mut f.owner).await;

    assert_eq!(f.show(&devs, room, Show::Screen, true).await, 204);
    assert!(f.stage.may_send(dev, SCREEN) && !f.stage.may_send(dev, CAMERA));
    assert!(f.stage.may_send(dev, "MICROPHONE"), "and goes on speaking");
    let screen = Shows::default().with(Show::Screen, true);
    assert_eq!(shows(&mut f.owner, dev).await, screen);
    assert_eq!(f.show(&devs, room, Show::Camera, true).await, 204);
    assert_eq!(
        shows(&mut f.owner, dev).await,
        screen.with(Show::Camera, true)
    );

    // Looks go on, and take nothing away.
    tokio::time::sleep(LOOK * 3).await;
    assert!(f.stage.may_send(dev, SCREEN) && f.stage.may_send(dev, CAMERA));

    // Whoever connects now learns of it too.
    let adas = f.adas.clone();
    let mut other = f.connect(&adas).await;
    assert_eq!(
        shows(&mut other, dev).await,
        screen.with(Show::Camera, true)
    );

    assert_eq!(f.show(&devs, room, Show::Screen, false).await, 204);
    assert!(!f.stage.may_send(dev, SCREEN) && f.stage.may_send(dev, CAMERA));
    settle(&mut f.owner).await;

    // Gone with the call, and not back with the next.
    talk(&mut dev_app, None).await;
    f.stage.leave(dev);
    f.enter(&devs, &mut dev_app, room).await;
    assert_eq!(shows(&mut f.owner, dev).await, Shows::default());
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_screens_and_nine_cameras_and_no_more(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let mut people = Vec::new();
    for n in 0..11 {
        let (user, token, mut app) = f.person(&format!("p{n}"), "member").await;
        f.enter(&token, &mut app, room).await;
        people.push((user, token, app));
    }
    // All at once: the last place is given once.
    for (show, most) in [(Show::Screen, 2), (Show::Camera, 9)] {
        let asks = people.iter().map(|(_, token, _)| {
            let ask = f.asks(token, room, show, true);
            tokio::spawn(async move { ask.send().await.unwrap().status().as_u16() })
        });
        let mut answers = Vec::new();
        for ask in asks.collect::<Vec<_>>() {
            answers.push(ask.await.unwrap());
        }
        let given = answers.iter().filter(|&&answer| answer == 204).count();
        let full = answers.iter().filter(|&&answer| answer == 409).count();
        assert_eq!((given, full), (most, 11 - most), "{show:?}");
        // Asking again for what one has takes no second place.
        let has = answers.iter().position(|&answer| answer == 204).unwrap();
        assert_eq!(f.show(&people[has].1, room, show, true).await, 204);
    }
    let sends = |source: &str| {
        let people = people.iter();
        let found: Vec<usize> = people
            .enumerate()
            .filter(|(_, (user, ..))| f.stage.may_send(*user, source))
            .map(|(at, _)| at)
            .collect();
        found
    };
    let (first, screens) = (sends(SCREEN), sends(SCREEN).len());
    assert_eq!((screens, sends(CAMERA).len()), (2, 9));
    // Whoever stops makes room.
    let late = (0..11).find(|at| !first.contains(at)).unwrap();
    assert_eq!(
        f.show(&people[first[0]].1, room, Show::Screen, false).await,
        204
    );
    assert_eq!(f.show(&people[late].1, room, Show::Screen, true).await, 204);
}

/// A pass that `LiveKit` renewed says what was allowed then: coming back with it gains nothing,
/// also when there is room.
#[sqlx::test(migrations = "../../migrations")]
async fn a_changed_app_shows_nothing_it_did_not_ask_for(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    f.enter(&devs, &mut dev_app, room).await;
    tokio::time::sleep(LOOK * 2).await;
    f.stage.cheat(dev, CAMERA);
    f.stage.cheat(dev, "SCREEN_SHARE_AUDIO");
    f.stage.until_sent(dev, CAMERA, false).await;
    assert!(!f.stage.may_send(dev, "SCREEN_SHARE_AUDIO"));

    // Nor by asking for the other thing right after.
    f.stage.cheat(dev, CAMERA);
    assert_eq!(f.show(&devs, room, Show::Screen, true).await, 204);
    assert!(f.stage.may_send(dev, SCREEN) && !f.stage.may_send(dev, CAMERA));
    assert!(
        f.stage.may_send(dev, "SCREEN_SHARE_AUDIO"),
        "with its sound"
    );
    assert!(f.stage.holds(dev), "corrected, not thrown out");
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_the_right_nothing_is_shown(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    f.enter(&devs, &mut dev_app, room).await;
    assert_eq!(f.show(&devs, room, Show::Screen, true).await, 204);
    let role = RoleId::from_uuid(Uuid::now_v7());
    let save = Op::SaveRole {
        known: Some(Permission::COUNT),
        id: role,
        copy_of: Some(f.member),
        name: "Hidden".into(),
        description: String::new(),
        rights: (RoleKind::Member.rights()).with(Permission::ShareScreen, Level::No),
    };
    f.owner.ack(save).await;
    f.owner.ack(Op::AssignRole { user: dev, role }).await;
    f.stage.until_sent(dev, SCREEN, false).await;
    assert_eq!(f.stage.rights(dev), Some((true, true)), "speaks and hears");
    for show in Show::ALL {
        assert_eq!(f.show(&devs, room, show, true).await, 403);
    }
    // Stopping needs no right.
    assert_eq!(f.show(&devs, room, Show::Screen, false).await, 204);
}

/// Muting takes the voice alone: whoever explains something on their screen goes on showing it. A
/// time out takes both.
#[sqlx::test(migrations = "../../migrations")]
async fn a_mute_leaves_the_screen_and_a_time_out_does_not(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    f.enter(&devs, &mut dev_app, room).await;
    assert_eq!(f.show(&devs, room, Show::Screen, true).await, 204);
    let adas = f.adas.clone();
    let mute = CallAction::Mute { on: true };
    assert_eq!(f.act(&adas, room, dev, mute).await, 204);
    tokio::time::sleep(LOOK * 2).await;
    assert!(f.stage.may_send(dev, SCREEN) && !f.stage.may_send(dev, "MICROPHONE"));

    f.owner.ack(time_out(dev, 60_000)).await;
    f.stage.until_sent(dev, SCREEN, false).await;
    assert_eq!(f.show(&devs, room, Show::Camera, true).await, 403);
}

/// After a new start of the server the calls go on, and so do the screens in them.
#[sqlx::test(migrations = "../../migrations")]
async fn a_restart_leaves_the_screens(pool: PgPool) {
    let mut f = fixture(pool).await;
    let room = f.channel(ChannelKind::Public, true, &[]).await;
    let (dev, devs, mut dev_app) = f.person("dev", "member").await;
    f.enter(&devs, &mut dev_app, room).await;
    assert_eq!(f.show(&devs, room, Show::Screen, true).await, 204);
    f.running.abort();
    let (server, _running) = start_with(f.pool.clone(), Some(livekit(&f.api))).await;
    f.server = server;
    let mut again = f.connect(&devs).await;
    talk(&mut again, Some(room)).await;
    let start = Instant::now();
    while !shows(&mut again, dev).await.screen {
        assert!(start.elapsed() < SOON);
    }
    tokio::time::sleep(LOOK * 2).await;
    assert!(f.stage.may_send(dev, SCREEN));
}
