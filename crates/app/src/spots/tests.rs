use gpui_kit::{Bounds, Pixels};
use sqlx::PgPool;

use crate::tests::{Ui, World};

async fn with_list(pool: PgPool, titles: &'static [&'static str], test: fn(&mut Ui)) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    tokio::task::spawn_blocking(move || {
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("online", Ui::online);
        ui.keys("ctrl-shift-n");
        ui.type_text("Website");
        ui.keys("enter");
        ui.until("the project's states", |ui| ui.shows("Button", "New task"));
        for title in titles {
            ui.keys("c");
            ui.type_text(title);
            ui.keys("ctrl-enter");
        }
        ui.keys("escape");
        ui.until("the task numbers", |ui| ui.shows("ListItem", "WEB-1 "));
        ui.until("the server to confirm", |ui| ui.pending() == 0);
        if ui.maybe_bounds("card-WEB-1").is_some() {
            ui.keys("ctrl-b");
        }
        test(ui);
    })
    .await
    .unwrap();
}

/// Runs the opening animations to their end.
fn settle(ui: &mut Ui) {
    for _ in 0..3 {
        ui.wait(150);
        ui.frame();
    }
}

/// The open picker, once it has dropped into place.
fn picker(ui: &mut Ui) -> Bounds<Pixels> {
    settle(ui);
    assert!(ui.maybe_bounds("picker").is_some(), "{:#?}", ui.nodes());
    ui.bounds("picker")
}

fn near(a: Pixels, b: Pixels) -> bool {
    (f32::from(a) - f32::from(b)).abs() <= 5.
}

/// 6 px under `at`, lined up with its left edge, or with its right one near the window's side.
fn hangs_under(ui: &mut Ui, at: Bounds<Pixels>) {
    let shown = picker(ui);
    let gap = f32::from(shown.top() - at.bottom()) / crate::scale::get();
    assert!((5. ..=7.).contains(&gap), "{shown:?} is not under {at:?}");
    assert!(
        near(shown.left(), at.left()) || near(shown.right(), at.right()),
        "{shown:?} does not line up with {at:?}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn a_picker_opens_under_the_cell_that_was_clicked(pool: PgPool) {
    with_list(pool, &["Fix login", "Write docs"], |ui| {
        for cell in [
            "status-WEB-1",
            "assignee-WEB-1",
            "priority-WEB-2",
            "status-WEB-2",
        ] {
            let at = ui.bounds(cell);
            ui.click(cell);
            hangs_under(ui, at);
            ui.keys("escape");
            assert!(ui.maybe_bounds("picker").is_none());
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn a_key_opens_the_picker_at_the_row_it_changes(pool: PgPool) {
    with_list(pool, &["Fix login", "Write docs"], |ui| {
        ui.keys("j");
        let first = ui.bounds("row-WEB-2");
        let (row, name) = if ui.focused().starts_with("WEB-2") {
            (first, "row-WEB-2")
        } else {
            (ui.bounds("row-WEB-1"), "row-WEB-1")
        };
        ui.keys("s");
        hangs_under(ui, row);
        ui.keys("escape");

        // A press elsewhere before the key does not pull the popup there.
        ui.click("search-tasks");
        ui.keys("escape");
        ui.keys("p");
        if ui.maybe_bounds("picker").is_some() {
            let row = ui.bounds(name);
            hangs_under(ui, row);
        }
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn the_details_sheet_opens_pickers_at_its_fields(pool: PgPool) {
    with_list(pool, &["Fix login"], |ui| {
        ui.click("row-WEB-1");
        ui.until("the sheet", |ui| ui.shows("Dialog", "WEB-1"));
        settle(ui);
        for field in ["property-Assignee", "property-Due date"] {
            let at = ui.bounds(field);
            ui.click(field);
            hangs_under(ui, at);
            ui.keys("escape");
        }
        // The key goes to the same field, though another control was pressed last.
        let at = ui.bounds("property-Priority");
        ui.keys("p");
        hangs_under(ui, at);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn filter_and_group_open_under_their_buttons(pool: PgPool) {
    with_list(pool, &["Fix login"], |ui| {
        let at = ui.bounds("filter");
        ui.keys("f");
        hangs_under(ui, at);
        ui.keys("escape");
        ui.click("filter");
        settle(ui);
        ui.click("filter-more");
        hangs_under(ui, at);
        ui.keys("escape");

        // From Ctrl+K too, whose own row was the last thing pressed.
        ui.keys("ctrl-k");
        ui.type_text("group");
        ui.wait(300);
        ui.keys("enter");
        ui.until("the picker", |ui| ui.shows("ListBox", "Group by"));
        let at = ui.bounds("group");
        hangs_under(ui, at);
        ui.keys("escape");
        ui.click("group");
        hangs_under(ui, at);
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn only_the_palette_is_centred(pool: PgPool) {
    with_list(pool, &["Fix login"], |ui| {
        ui.keys("ctrl-k");
        ui.wait(300);
        let palette = ui.bounds("palette");
        let window = ui.bounds("workspace");
        assert!(near(palette.center().x, window.center().x), "{palette:?}");
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn near_the_bottom_a_picker_opens_above_and_stays_in_the_window(pool: PgPool) {
    with_list(pool, &["Fix login"], |ui| {
        ui.keys("g b");
        ui.click("sprint-new");
        ui.until("the sprint's number", |ui| ui.shows("Group", "Sprint 1"));
        ui.click("plan-WEB-1");
        ui.until("saved", |ui| ui.pending() == 0);
        ui.click("backlog-start");
        ui.click("start-confirm");
        ui.until("the start", |ui| ui.pending() == 0);
        ui.keys("g s");
        ui.until("the task", |ui| ui.shows("Row", "WEB-1 Fix login"));
        ui.keys("j x");
        settle(ui);
        let button = ui.bounds("bulk-status");
        ui.click("bulk-status");
        let (shown, window) = (picker(ui), ui.bounds("workspace"));
        assert!(shown.bottom() <= button.top(), "{shown:?} {button:?}");
        assert!(shown.top() >= window.top() && shown.right() <= window.right());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn a_command_with_nothing_on_the_page_opens_in_the_pages_corner(pool: PgPool) {
    with_list(pool, &["Fix login"], |ui| {
        ui.keys("ctrl-k");
        ui.type_text("workspace currency");
        ui.keys("enter");
        ui.until("the picker", |ui| ui.shows("ListBox", ""));
        let (shown, window) = (picker(ui), ui.bounds("workspace"));
        assert!(shown.left() > window.center().x, "{shown:?}");
        assert!(shown.right() <= window.right());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "bounds are recorded in debug builds only"
)]
async fn a_button_pressed_by_key_opens_its_picker_at_itself(pool: PgPool) {
    with_list(pool, &["Fix login"], |ui| {
        ui.keys("ctrl-shift-m");
        ui.until("the owner", |ui| ui.shows("ListItem", "Owner"));
        ui.click("settings-general");
        let at = ui.bounds("settings-zone");
        for _ in 0..60 {
            if ui.focused().starts_with("Time zone, ") {
                break;
            }
            ui.keys("tab");
        }
        assert!(ui.focused().starts_with("Time zone, "), "{}", ui.focused());
        ui.press("enter");
        hangs_under(ui, at);
    })
    .await;
}
