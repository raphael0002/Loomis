//! The small window of a call: when it comes, what it does, and how it is turned off.
use gpui_kit::base::Root;

use super::*;

/// As Loomis hears of being minimised, and of being back.
fn minimise(ui: &mut Ui, hidden: bool) {
    let root = ui.root;
    root.update(&mut ui.cx, |this, window, cx| {
        this.minimised(hidden, window, cx);
    })
    .unwrap();
    ui.cx.run_until_parked();
}

fn windows(ui: &Ui) -> usize {
    ui.app.windows().len()
}

fn small(ui: &Ui) -> Ui<Root> {
    let mut windows = ui.app.windows().into_iter();
    let root = windows
        .find_map(|window| window.downcast::<Root>())
        .unwrap();
    Ui::wrap(ui.app.clone(), root)
}

fn wanted(ui: &mut Ui) -> bool {
    let root = ui.root;
    root.read_with(&ui.app, |this, _| this.prefs.calls().small_window)
        .unwrap()
}

/// In a call, alone.
fn called(ui: &mut Ui) -> Told {
    let told = play(ui);
    ui.keys("ctrl-shift-j");
    joined(ui, &told, 1);
    tell(ui, &told, talking(Vec::new()));
    told
}

#[sqlx::test(migrations = "../../migrations")]
async fn it_comes_with_a_minimised_loomis_and_goes_again(pool: PgPool) {
    with_voice(pool, |ui, _| {
        minimise(ui, true);
        assert_eq!(windows(ui), 1, "nobody is in a call");
        minimise(ui, false);

        let told = called(ui);
        minimise(ui, true);
        assert_eq!(windows(ui), 2);
        minimise(ui, true);
        assert_eq!(windows(ui), 2, "there is one of it");
        minimise(ui, false);
        assert_eq!(windows(ui), 1);
        assert!(!left(&told), "the call goes on");
    })
    .await;
}

/// Back and away again while the window is still opening.
#[sqlx::test(migrations = "../../migrations")]
async fn a_quick_there_and_back_leaves_one_window(pool: PgPool) {
    with_voice(pool, |ui, _| {
        called(ui);
        ui.root
            .update(&mut ui.cx, |this, window, cx| {
                for hidden in [true, false, true] {
                    this.minimised(hidden, window, cx);
                }
            })
            .unwrap();
        ui.cx.run_until_parked();
        assert_eq!(windows(ui), 2);
        minimise(ui, false);
        assert_eq!(windows(ui), 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_that_was_asked_for_stays(pool: PgPool) {
    with_voice(pool, |ui, _| {
        called(ui);
        ui.click("call-pop-out");
        minimise(ui, true);
        assert_eq!(windows(ui), 2);
        minimise(ui, false);
        assert_eq!(windows(ui), 2);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn closed_it_leaves_the_call_alone(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = called(ui);
        minimise(ui, true);
        let mut window = small(ui);
        assert!(
            window.shows("Button", "Open Loomis"),
            "{:#?}",
            window.nodes()
        );
        window.click("pop-out-close");
        assert_eq!(windows(ui), 1);
        assert!(!left(&told));
        minimise(ui, false);
        minimise(ui, true);
        assert_eq!(windows(ui), 1, "not again in this call");
        assert!(wanted(ui), "but in the next one");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn it_is_turned_off_from_itself_and_on_in_settings(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = called(ui);
        minimise(ui, true);
        let mut window = small(ui);
        window.click("pop-out-more");
        window.click("pop-out-never");
        assert_eq!(windows(ui), 1);
        assert!(!wanted(ui) && !left(&told));

        ui.keys("escape ctrl-shift-m");
        ui.click("settings-voice");
        assert!(ui.shows("Switch", "Small window while Loomis is minimised"));
        ui.click("small-window");
        assert!(wanted(ui));
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn its_buttons_are_those_of_the_call(pool: PgPool) {
    with_voice(pool, |ui, _| {
        let told = called(ui);
        minimise(ui, true);
        let mut window = small(ui);
        let was = setup(&told).muted;
        window.click("pop-out-mute");
        assert_eq!(setup(&told).muted, !was);
        window.click("pop-out-leave");
        assert!(left(&told));
        ui.until("it is gone", |ui| windows(ui) == 1);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_closed_loomis_goes_on_with_the_small_window_unless_someone_wants_it_to_end(
    pool: PgPool,
) {
    with_voice(pool, |ui, _| {
        let close = |ui: &mut Ui| {
            let root = ui.root;
            let stays = root
                .update(&mut ui.cx, |this, window, cx| this.closed(window, cx))
                .unwrap();
            ui.cx.run_until_parked();
            stays
        };
        let told = called(ui);
        assert!(close(ui));
        assert_eq!(windows(ui), 2, "the call moved to its small window");
        assert!(!left(&told));
        let unseen = |ui: &Ui| {
            let unseen = |this: &crate::views::Workspace, _: &gpui_kit::App| this.call_is_unseen();
            ui.root.read_with(&ui.app, unseen).unwrap()
        };
        assert_eq!(unseen(ui), crate::keys::MAC);
        minimise(ui, false);

        // Someone started Loomis again: no link waits, and nothing breaks.
        let root = ui.root;
        root.update(&mut ui.cx, |this, window, cx| {
            this.look_for_link(window, cx);
        })
        .unwrap();

        root.update(&mut ui.cx, |this, _, cx| this.toggle_stays(cx))
            .unwrap();
        assert!(!close(ui));
        assert_eq!(windows(ui), 1);

        // Without the small window nothing would show the open microphone: it goes to the taskbar.
        root.update(&mut ui.cx, |this, _, cx| this.toggle_stays(cx))
            .unwrap();
        assert!(close(ui));
        let mut window = small(ui);
        window.click("pop-out-close");
        assert_eq!(windows(ui), 1);
        assert!(unseen(ui) && !left(&told));
    })
    .await;
}
