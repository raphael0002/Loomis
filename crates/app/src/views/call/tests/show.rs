//! Screens and cameras in a call.
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
    time::Instant,
};

use domain::Show;
use gpui_kit::base::Root;
use protocol::Here;
use voice::{
    Film, Frame, Kind, NotShown, Offer, Picture, Pictures, Preview, Showing, Size, Source, Style,
};

use super::*;
use crate::views::call::seat::Spot;

const SCREEN: Source = Source {
    kind: Kind::Screen,
    id: 0,
};
const WINDOW: Source = Source {
    kind: Kind::Window,
    id: 7,
};

/// What the computer of a test has, and what the call was told.
struct Studio {
    told: Told,
    pictures: Rc<RefCell<Vec<Pictures>>>,
    /// The cameras that were tried, and the way to end the last one.
    tried: Rc<RefCell<Vec<Option<String>>>>,
    ends: Rc<RefCell<Option<watch::Sender<Option<NotShown>>>>>,
}

fn grey(wide: u32, high: u32) -> Picture {
    Frame::plain(wide, high, 120).picture(None)
}

fn studio(ui: &mut Ui) -> Studio {
    let told = play(ui);
    let studio = Studio {
        told: Rc::clone(&told),
        pictures: Rc::default(),
        tried: Rc::default(),
        ends: Rc::default(),
    };
    let (pictures, tried) = (Rc::clone(&studio.pictures), Rc::clone(&studio.tried));
    let ends = Rc::clone(&studio.ends);
    ui.root
        .update(&mut ui.cx, |this, _, _| {
            this.calls.sound.join = Box::new(move |_, setup| {
                let (call, state, wanted) = Call::played(setup);
                pictures.borrow_mut().push(call.pictures());
                told.borrow_mut().push((state, wanted));
                call
            });
            this.calls.sound.shares = true;
            this.calls.sound.offers = Box::new(|| {
                let (to, offers) = tokio::sync::mpsc::unbounded_channel();
                for (source, title) in [(SCREEN, "Display"), (WINDOW, "Plans")] {
                    for picture in [None, Some(grey(160, 90))] {
                        let title = title.to_owned();
                        let offer = Offer {
                            source,
                            title,
                            picture,
                        };
                        to.send(offer).unwrap();
                    }
                }
                offers
            });
            this.calls.sound.cameras = Arc::new(|| vec![device("front"), device("desk")]);
            this.calls.sound.preview = Box::new(move |_, device| {
                tried.borrow_mut().push(device);
                let (preview, end) = Preview::played();
                *ends.borrow_mut() = Some(end);
                preview
            });
        })
        .unwrap();
    studio
}

/// The owner in the call of "standup" with a second member; `LiveKit` says who of them is there.
async fn in_call(pool: PgPool, test: impl FnOnce(&mut Ui, &Studio, UserId) + Send + 'static) {
    let people = Arc::<Mutex<Vec<UserId>>>::default();
    let world = World::start_with_people(pool, people.clone()).await;
    people.lock().unwrap().push(world.owner);
    let member = world.member("member").await;
    let (ours, theirs) = (world.token(world.owner).await, world.token(member).await);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(world.server, world.workspace, world.owner, &ours);
        ready(ui);
        // Tiles glide by the real clock; a click would miss a button on its way.
        ui.cx.update(|_, cx| cx.set_reduce_motion(true));
        let channel = ChannelId::from_uuid(Uuid::now_v7());
        let op = Op::CreateChannel {
            id: channel,
            kind: ChannelKind::Public,
            name: "standup".to_owned(),
            topic: String::new(),
            members: Vec::new(),
            voice: true,
        };
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                this.mutate(op, cx);
                this.open_channel(channel, window, cx);
            })
            .unwrap();
        ui.until("the channel is saved", |ui| ui.pending() == 0);
        let other = engine(&world, member, theirs);
        ui.until("the channel is there", |_| {
            other.model().channel(channel).is_some()
        });
        other.set_voice(Some(channel));
        ui.until("they are in", |ui| seen(ui, channel) == [member]);
        let studio = studio(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &studio.told, 1);
        tell(ui, &studio.told, talking(Vec::new()));
        ui.until("both are in", |ui| seen(ui, channel).len() == 2);
        ui.frame();
        test(ui, &studio, member);
    })
    .await
    .unwrap();
}

/// Applications come first; the screen is on the other tab.
fn list_with_card(ui: &mut Ui, card: &str) {
    ui.click("call-dock-share");
    if card == "choose-0" {
        ui.click("choose-screens");
    }
    ui.until("the cards", |ui| ui.maybe_bounds(card).is_some());
}

fn share(ui: &mut Ui, studio: &Studio, card: &str) {
    list_with_card(ui, card);
    ui.click(card);
    ui.click("choose-share");
    ui.until("it is shared", |_| setup(&studio.told).screen.is_some());
    ui.cx.run_until_parked();
}

fn windows(ui: &Ui) -> usize {
    ui.app.windows().len()
}

/// How it stands with what is shown now.
fn with(studio: &Studio, screen: Showing, camera: Showing) -> State {
    let setup = setup(&studio.told);
    State {
        screen,
        screen_turn: setup.screen.map_or(0, |share| share.turn),
        camera,
        camera_turn: setup.camera.map_or(0, |camera| camera.turn),
        ..talking(Vec::new())
    }
}

fn screen_of(who: UserId) -> Film {
    Film {
        who,
        show: Show::Screen,
    }
}

fn camera_of(who: UserId) -> Film {
    Film {
        who,
        show: Show::Camera,
    }
}

fn large(ui: &mut Ui) -> Option<Spot> {
    let root = ui.root;
    root.read_with(&ui.app, |this, _| {
        this.calls
            .current
            .as_ref()
            .and_then(|call| call.screen.large)
    })
    .unwrap()
}

fn me(ui: &mut Ui) -> UserId {
    let root = ui.root;
    root.read_with(&ui.app, |this, _| this.engine.model().me())
        .unwrap()
}

fn shown(films: impl IntoIterator<Item = Film>) -> State {
    State {
        shown: films.into_iter().collect(),
        ..talking(Vec::new())
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_screen_is_chosen_shared_and_stopped_from_its_sign(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        ui.click("call-dock-share");
        ui.until("the cards", |ui| ui.maybe_bounds("choose-1").is_some());
        assert!(ui.shows("Button", "Plans"), "{:#?}", ui.nodes());
        assert!(
            !ui.shows("Button", "Screen 1"),
            "screens have their own tab"
        );
        ui.click("choose-screens");
        ui.until("the screens", |ui| ui.shows("Button", "Screen 1"));
        assert!(!ui.shows("Button", "Plans"));
        ui.click("choose-share");
        assert!(setup(&studio.told).screen.is_none(), "nothing was chosen");
        ui.keys("escape");
        assert!(!ui.shows("Heading", "Share your screen"));

        share(ui, studio, "choose-0");
        let sent = setup(&studio.told).screen.unwrap();
        assert_eq!((sent.source, sent.style), (SCREEN, Style::Text));
        assert!(!ui.shows("Heading", "Share your screen"), "the dialog went");
        assert!(
            ui.shows("ListItem", "Your screen, live"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "Stop sharing your screen"));
        assert_eq!(windows(ui), 2, "the line with Stop, and no frame");

        let app = ui.app.clone();
        let signs = app.windows().into_iter().skip(1);
        let mut signs = signs.filter_map(|window| window.downcast::<Root>());
        let mut line = signs
            .find_map(|root| {
                let mut one = Ui::wrap(app.clone(), root);
                one.shows("Status", "Others see what you share")
                    .then_some(one)
            })
            .expect("the line");
        line.click("share-stop");
        // Dropping it would close it: it has to go by itself.
        std::mem::forget(line);
        ui.cx.run_until_parked();
        assert!(setup(&studio.told).screen.is_none());
        assert_eq!(windows(ui), 1);
        ui.until("its tile is gone", |ui| {
            !ui.shows("ListItem", "Your screen")
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_window_has_no_frame_and_the_chosen_quality(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        ui.click("call-dock-share");
        ui.until("the cards", |ui| ui.maybe_bounds("choose-1").is_some());
        ui.click("choose-video");
        ui.keys("escape");
        share(ui, studio, "choose-1");
        let sent = setup(&studio.told).screen.unwrap();
        assert_eq!((sent.source, sent.style), (WINDOW, Style::Video));
        assert!(sent.sound, "unless it is turned off");
        assert_eq!(windows(ui), 2, "only the line with Stop");
        ui.click("call-share-stop");
        assert!(setup(&studio.told).screen.is_none());
        assert_eq!(windows(ui), 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn leaving_a_lock_and_a_lost_call_end_the_sharing(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        for here in [Here::LOCKED, Here::ASLEEP] {
            share(ui, studio, "choose-0");
            ui.root
                .update(&mut ui.cx, |this, _, cx| this.follow_place(here, cx))
                .unwrap();
            ui.cx.run_until_parked();
            assert!(setup(&studio.told).screen.is_none(), "{here:?}");
            assert_eq!(windows(ui), 1);
        }

        share(ui, studio, "choose-0");
        tell(ui, &studio.told, over(End::Lost));
        joined(ui, &studio.told, 2);
        assert!(setup(&studio.told).screen.is_none(), "it does not go on");
        assert_eq!(windows(ui), 1);
        tell(ui, &studio.told, talking(Vec::new()));

        share(ui, studio, "choose-0");
        ui.click("call-dock-leave");
        assert!(left(&studio.told));
        assert_eq!(windows(ui), 1);
    })
    .await;
}

/// It was still being made as its film went: kept, it would be the first one of the next share.
#[sqlx::test(migrations = "../../migrations")]
async fn a_picture_that_comes_late_is_not_kept(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        let me = me(ui);
        let film = screen_of(me);
        let came = |ui: &mut Ui| {
            let frame = Frame::plain(64, 36, 120);
            ui.root
                .update(&mut ui.cx, |this, _, cx| {
                    let shot = super::super::films::shot(film, &frame, None).unwrap();
                    this.films_came(vec![(film, shot)], cx);
                    this.calls.films.shots.contains_key(&film)
                })
                .unwrap()
        };
        share(ui, studio, "choose-0");
        assert!(came(ui), "while it is shared");
        ui.click("call-share-stop");
        assert!(!came(ui), "and not after");
        ui.click("call-dock-leave");
        assert!(!came(ui), "nor without a call");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_film_asked_for_twice_opens_one_window(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        let film = screen_of(me(ui));
        tell(ui, &studio.told, shown([film]));
        let before = windows(ui);
        ui.root
            .update(&mut ui.cx, |this, _, cx| {
                this.open_theater(film, cx);
                this.open_theater(film, cx);
            })
            .unwrap();
        ui.cx.run_until_parked();
        assert_eq!(windows(ui), before + 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_window_that_closes_says_why_it_is_over(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        share(ui, studio, "choose-1");
        tell(ui, &studio.told, with(studio, Showing::On, Showing::Off));
        let failed = Showing::Failed(NotShown::Gone);
        tell(ui, &studio.told, with(studio, failed, Showing::Off));
        assert!(setup(&studio.told).screen.is_none());
        assert!(
            ui.shows("Alert", "the window is closed"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn nobody_is_seen_before_they_saw_themselves(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        ui.click("call-dock-camera");
        assert!(ui.shows("Heading", "Your camera"), "{:#?}", ui.nodes());
        assert_eq!(*studio.tried.borrow(), [None]);
        assert!(setup(&studio.told).camera.is_none());
        ui.until("the cameras", |ui| {
            ui.maybe_bounds("choose-camera-1").is_some()
        });
        ui.click("choose-camera-1");
        assert_eq!(studio.tried.borrow().last(), Some(&Some("desk".to_owned())));
        ui.click("choose-camera");
        ui.until("it is on", |_| setup(&studio.told).camera.is_some());
        let sent = setup(&studio.told).camera.unwrap();
        assert_eq!(sent.device.as_deref(), Some("desk"));
        // The preview stays until the call has the camera, or it would go off in between.
        assert!(!studio.ends.borrow().as_ref().unwrap().is_closed());
        assert!(ui.shows("Heading", "Your camera"));
        tell(ui, &studio.told, with(studio, Showing::Off, Showing::On));
        assert!(!ui.shows("Heading", "Your camera"));
        assert!(ui.shows("ListItem", "camera on"), "{:#?}", ui.nodes());

        ui.click("call-dock-camera");
        assert!(setup(&studio.told).camera.is_none());
        // The one taken last is there again.
        ui.click("call-dock-camera");
        assert_eq!(studio.tried.borrow().last(), Some(&Some("desk".to_owned())));
        let end = studio.ends.borrow().as_ref().unwrap().clone();
        end.send_replace(Some(NotShown::Refused));
        ui.cx.run_until_parked();
        assert!(
            ui.shows("Alert", "cannot use the camera"),
            "{:#?}",
            ui.nodes()
        );
        ui.click("choose-camera");
        assert!(setup(&studio.told).camera.is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn who_shares_sees_their_own_screen_and_nobody_fills_the_room(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        share(ui, studio, "choose-0");
        let film = Film {
            who: me(ui),
            show: Show::Screen,
        };
        let pictures = studio.pictures.borrow().last().unwrap().clone();
        pictures.put(film, Frame::plain(640, 360, 90));
        ui.until("the picture", |ui| {
            let root = ui.root;
            root.read_with(&ui.app, |this, _| {
                this.calls.films.shots.contains_key(&film)
            })
            .unwrap()
        });
        assert_eq!(large(ui), None);
        ui.click("call-tile-stop");
        assert!(setup(&studio.told).screen.is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_screen_of_another_fills_the_room_once(pool: PgPool) {
    in_call(pool, |ui, studio, member| {
        let film = screen_of(member);
        tell(ui, &studio.told, shown([film]));
        assert_eq!(large(ui), Some(Spot::Screen(member)));
        ui.keys("escape");
        assert_eq!(large(ui), None, "everybody again");
        tell(ui, &studio.told, shown([film]));
        assert_eq!(large(ui), None, "it was there before");
        tell(ui, &studio.told, shown([]));
        tell(ui, &studio.told, shown([film]));
        assert_eq!(large(ui), Some(Spot::Screen(member)), "a new one");
        tell(ui, &studio.told, shown([]));
        assert_eq!(large(ui), None);
    })
    .await;
}

/// F11 and Escape, and the button on the picture: it lies over the whole window, without a frame.
#[sqlx::test(migrations = "../../migrations")]
async fn a_shared_screen_goes_from_edge_to_edge(pool: PgPool) {
    in_call(pool, |ui, studio, member| {
        let film = screen_of(member);
        tell(ui, &studio.told, shown([film]));
        let pictures = studio.pictures.borrow().last().unwrap().clone();
        pictures.put(film, Frame::plain(640, 360, 90));
        ui.until("the picture", |ui| {
            ui.maybe_bounds("call-tile-full").is_some()
        });
        let tile = format!("call-shared-{member}");
        let before = ui.bounds(&tile);
        ui.click("call-tile-full");
        ui.cx.run_until_parked();
        let room = ui.bounds("call-room");
        assert_eq!(ui.bounds(&tile), room, "from edge to edge");
        assert!(room.size.width > before.size.width);
        assert!(ui.maybe_bounds("call-chat").is_none(), "no head over it");
        ui.keys("escape");
        ui.cx.run_until_parked();
        assert!(ui.maybe_bounds("call-chat").is_some());
        ui.keys("f11");
        ui.cx.run_until_parked();
        assert_eq!(ui.bounds(&tile), ui.bounds("call-room"));
        tell(ui, &studio.told, shown([]));
        assert!(
            ui.maybe_bounds("call-chat").is_some(),
            "over with the sharing"
        );
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_shared_screen_is_watched_only_where_it_is_seen(pool: PgPool) {
    in_call(pool, |ui, studio, member| {
        let film = screen_of(member);
        tell(ui, &studio.told, shown([film]));
        assert!(ui.shows("ListItem", "screen, live"), "{:#?}", ui.nodes());
        assert!(setup(&studio.told).watched.contains_key(&film));

        let pictures = studio.pictures.borrow().last().unwrap().clone();
        let there = |ui: &mut Ui| {
            let root = ui.root;
            root.read_with(&ui.app, |this, _| {
                this.calls.films.shots.contains_key(&film)
            })
            .unwrap()
        };
        pictures.put(film, Frame::plain(640, 360, 90));
        ui.until("the picture", |ui| there(ui));

        ui.click("call-tile-hide");
        assert!(setup(&studio.told).watched.is_empty(), "it is not sent");
        assert!(!there(ui), "its picture was given back");
        ui.click("call-tile-watch");
        assert!(setup(&studio.told).watched.contains_key(&film));

        // On another page nobody sees it.
        ui.keys("escape g m");
        let asked = Cell::new(0);
        ui.until("it is not sent", |ui| {
            asked.set(asked.get() + 1);
            std::thread::sleep(Duration::from_millis(100));
            ui.cx.executor().advance_clock(Duration::from_secs(1));
            ui.cx.run_until_parked();
            setup(&studio.told).watched.is_empty()
        });
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_screen_in_its_own_window_goes_when_it_is_over(pool: PgPool) {
    in_call(pool, |ui, studio, member| {
        let film = screen_of(member);
        tell(ui, &studio.told, shown([film]));
        let pictures = studio.pictures.borrow().last().unwrap().clone();
        pictures.put(film, Frame::plain(640, 360, 90));
        ui.until("the picture", |ui| {
            ui.maybe_bounds("call-tile-window").is_some()
        });
        ui.click("call-tile-window");
        ui.cx.run_until_parked();
        assert_eq!(windows(ui), 2);
        assert_eq!(setup(&studio.told).watched.get(&film), Some(&Size::Large));
        ui.click("call-tile-window");
        ui.cx.run_until_parked();
        assert_eq!(windows(ui), 2, "there is one of it");
        tell(ui, &studio.told, shown([]));
        assert_eq!(windows(ui), 1);
        assert!(setup(&studio.told).watched.is_empty());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_camera_covers_its_tile_and_can_be_hidden(pool: PgPool) {
    in_call(pool, |ui, studio, member| {
        let film = camera_of(member);
        tell(ui, &studio.told, shown([film]));
        assert!(setup(&studio.told).watched.contains_key(&film));
        ui.right_click(&format!("call-tile-{member}"));
        assert!(
            ui.shows("MenuItem", "Hide their camera"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("escape");
        ui.root
            .update(&mut ui.cx, |this, _, cx| this.hide_film(film, cx))
            .unwrap();
        ui.cx.run_until_parked();
        assert!(!setup(&studio.told).watched.contains_key(&film));
        // Another time it is shown again.
        tell(ui, &studio.told, shown([]));
        tell(ui, &studio.told, shown([film]));
        assert!(setup(&studio.told).watched.contains_key(&film));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn whoever_is_not_in_the_call_for_the_server_shows_nothing(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let studio = studio(ui);
        ui.keys("ctrl-shift-j");
        joined(ui, &studio.told, 1);
        tell(ui, &studio.told, talking(Vec::new()));
        list_with_card(ui, "choose-0");
        ui.click("choose-0");
        ui.click("choose-share");
        ui.until("the answer", |ui| ui.shows("Alert", "did not take it"));
        assert!(setup(&studio.told).screen.is_none());
        assert_eq!(windows(ui), 1);
    })
    .await;
}

/// Closed to the tray nobody sees the preview, so the camera goes off.
#[sqlx::test(migrations = "../../migrations")]
async fn a_closed_loomis_looks_through_no_camera(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        ui.click("call-dock-camera");
        assert!(!studio.ends.borrow().as_ref().unwrap().is_closed());
        let root = ui.root;
        let stays = root.update(&mut ui.cx, |this, window, cx| this.closed(window, cx));
        assert!(stays.unwrap());
        ui.cx.run_until_parked();
        assert!(!ui.shows("Heading", "Your camera"));
        assert!(studio.ends.borrow().as_ref().unwrap().is_closed());
        assert!(setup(&studio.told).camera.is_none());
    })
    .await;
}

/// The server takes its time, and whoever pressed Cancel meanwhile is not seen after all.
#[sqlx::test(migrations = "../../migrations")]
async fn a_camera_called_off_never_goes_on(pool: PgPool) {
    let world = pool.clone();
    in_call(pool, move |ui, studio, _| {
        let runtime = tokio::runtime::Handle::current();
        for key in ["escape", "cancel"] {
            ui.click("call-dock-camera");
            // Whoever asks the server for anything has to wait for this.
            let mut busy = runtime.block_on(world.begin()).unwrap();
            let lock = sqlx::query("LOCK TABLE sessions IN ACCESS EXCLUSIVE MODE");
            runtime.block_on(lock.execute(&mut *busy)).unwrap();
            // Pressed without waiting for the answer.
            ui.click("choose-camera");
            assert!(setup(&studio.told).camera.is_none(), "still asking");
            if key == "escape" {
                ui.keys("escape");
            } else {
                ui.click("choose-cancel");
            }
            assert!(!ui.shows("Heading", "Your camera"));
            runtime.block_on(busy.rollback()).unwrap();
            let asked = Instant::now();
            ui.until("the answer had its time", |_| {
                asked.elapsed() > Duration::from_millis(800)
            });
            assert!(setup(&studio.told).camera.is_none(), "after {key}");
        }
        ui.until("the place is free", |ui| {
            let own = |this: &crate::views::Workspace, _: &gpui_kit::App| {
                let model = this.engine.model();
                model.in_call(model.me()).map(|call| call.shows)
            };
            let shows = ui.root.read_with(&ui.app, own).unwrap();
            shows.is_some_and(|shows| shows.is_empty())
        });
    })
    .await;
}

/// The keyboard closes every window, also the line with Stop.
#[sqlx::test(migrations = "../../migrations")]
async fn nothing_is_shared_without_its_sign(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        share(ui, studio, "choose-1");
        assert_eq!(windows(ui), 2);
        let line = ui.app.clone().windows()[1];
        line.update(&mut ui.cx, |_, window, _| window.remove_window())
            .unwrap();
        ui.cx.run_until_parked();
        assert!(setup(&studio.told).screen.is_none());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_screen_put_away_takes_its_window_along(pool: PgPool) {
    in_call(pool, |ui, studio, member| {
        let film = screen_of(member);
        tell(ui, &studio.told, shown([film]));
        let pictures = studio.pictures.borrow().last().unwrap().clone();
        pictures.put(film, Frame::plain(640, 360, 90));
        ui.until("the picture", |ui| {
            ui.maybe_bounds("call-tile-window").is_some()
        });
        ui.click("call-tile-window");
        ui.cx.run_until_parked();
        assert_eq!(windows(ui), 2);
        ui.click("call-tile-hide");
        ui.cx.run_until_parked();
        assert_eq!(windows(ui), 1);
        assert!(setup(&studio.told).watched.is_empty());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_screen_is_shared_and_watched_with_or_without_its_sound(pool: PgPool) {
    in_call(pool, |ui, studio, member| {
        ui.click("call-dock-share");
        ui.until("the cards", |ui| ui.maybe_bounds("choose-1").is_some());
        assert!(ui.shows("Switch", "Share sound"));
        ui.click("choose-sound");
        ui.keys("escape");
        share(ui, studio, "choose-1");
        assert!(!setup(&studio.told).screen.unwrap().sound);
        ui.click("call-share-stop");

        let film = screen_of(member);
        tell(ui, &studio.told, shown([film]));
        let pictures = studio.pictures.borrow().last().unwrap().clone();
        pictures.put(film, Frame::plain(640, 360, 90));
        ui.until("the picture", |ui| {
            ui.maybe_bounds("call-tile-hide").is_some()
        });
        assert!(ui.maybe_bounds("call-tile-sound").is_none(), "it has none");
        let loud = State {
            loud_screens: [member].into(),
            ..shown([film])
        };
        tell(ui, &studio.told, loud);
        ui.click("call-tile-sound");
        assert!(setup(&studio.told).quiet_screens.contains(&member));
        assert!(ui.shows("Button", "Turn on the sound of"));
        ui.click("call-tile-sound");
        assert!(setup(&studio.told).quiet_screens.is_empty());

        // Put away, it is not heard either.
        ui.click("call-tile-hide");
        assert!(setup(&studio.told).quiet_screens.contains(&member));
        ui.click("call-tile-watch");
        assert!(setup(&studio.told).quiet_screens.is_empty());
    })
    .await;
}

/// The call is slower than the hand: it may still say how the last one ended.
#[sqlx::test(migrations = "../../migrations")]
async fn what_ended_before_does_not_end_the_next_one(pool: PgPool) {
    in_call(pool, |ui, studio, _| {
        share(ui, studio, "choose-1");
        let failed = Showing::Failed(NotShown::Gone);
        let old = with(studio, failed, Showing::Off);
        tell(ui, &studio.told, old.clone());
        ui.until("it is over", |_| setup(&studio.told).screen.is_none());
        share(ui, studio, "choose-1");
        let again = setup(&studio.told).screen;
        // Something else about the call changed.
        let weak = [me(ui)].into();
        tell(ui, &studio.told, State { weak, ..old });
        assert_eq!(setup(&studio.told).screen, again, "the new one goes on");
        assert!(ui.shows("Button", "Stop sharing your screen"));
        tell(ui, &studio.told, with(studio, failed, Showing::Off));
        assert!(setup(&studio.told).screen.is_none(), "its own end counts");
    })
    .await;
}
