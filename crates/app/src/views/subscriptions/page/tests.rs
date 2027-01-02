use domain::{Day, SubscriptionId};
use protocol::SubscriptionRow;
use sqlx::PgPool;

use super::{
    super::super::tests::{list_with, with_owner},
    *,
};
use crate::tests::{Ui, World};

const PAGE: &str = "Subscriptions";

fn saved(ui: &mut Ui) {
    ui.until("saved", |ui| ui.pending() == 0);
}

fn says(ui: &mut Ui, role: &str, text: &str) {
    assert!(ui.shows(role, text), "{role} {text}: {:#?}", ui.nodes());
}

fn lacks(ui: &mut Ui, role: &str, text: &str) {
    assert!(!ui.shows(role, text), "{role} {text}: {:#?}", ui.nodes());
}

/// Every subscription this window has, archived ones too, by name.
fn rows(ui: &mut Ui) -> Vec<SubscriptionRow> {
    let mut rows: Vec<_> = ui
        .root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            let projects: Vec<_> = model.projects().map(|project| project.id).collect();
            (projects.into_iter())
                .flat_map(|id| {
                    let live = model.subscriptions(id).into_iter();
                    live.chain(model.archived_subscriptions(id))
                })
                .cloned()
                .collect()
        })
        .unwrap();
    rows.sort_by_key(|row: &SubscriptionRow| row.name.clone());
    rows
}

/// Adds one in the form, renewing in `days` days at `price` a year.
fn add(ui: &mut Ui, name: &str, price: &str, days: i32) {
    ui.keys("g shift-n");
    says(ui, "Dialog", "Add a subscription");
    ui.type_text(name);
    ui.click("form-amount");
    ui.type_text(price);
    ui.click("form-renews");
    ui.type_text(&today().plus(days).to_string());
    ui.click("form-save");
    lacks(ui, "Dialog", "Add a subscription");
    saved(ui);
}

#[test]
fn a_renewal_says_how_far_off_it_is() {
    assert_eq!(away(0), "today");
    assert_eq!(away(1), "in 1 day");
    assert_eq!(away(-1), "1 day late");
    assert_eq!(away(-3), "3 days late");
}

/// The page explains itself, its form says what is wrong, and the first one is added up.
#[sqlx::test(migrations = "../../migrations")]
async fn a_subscription_is_added_and_added_up(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.click("tree-Website-subscriptions");
        says(ui, "Region", PAGE);
        says(ui, "Label", "No subscriptions yet");
        ui.click("subscriptions-first");
        says(ui, "Dialog", "Add a subscription");
        assert_eq!(ui.focused(), "Name");
        ui.keys("enter");
        for why in ["Say what it is", "Type what it costs", "Pick a day"] {
            says(ui, "Alert", why);
        }
        assert_eq!(ui.pending(), 0);
        says(ui, "Label", "No passwords here.");

        ui.type_text("example.com");
        ui.click("form-provider");
        ui.type_text("Namecheap");
        ui.click("form-amount");
        ui.type_text("12");
        ui.click("form-renews");
        ui.type_text(&today().plus(60).to_string());
        ui.click("form-site");
        ui.type_text("javascript:alert(1)");
        ui.click("form-save");
        says(ui, "Alert", "Type a web address");
        ui.keys("ctrl-a");
        ui.type_text("namecheap.com");
        ui.click("form-save");
        lacks(ui, "Dialog", "Add a subscription");
        says(ui, "Alert", "Added example.com.");
        saved(ui);

        let row = rows(ui).remove(0);
        assert_eq!((row.amount_minor, row.currency.as_str()), (1_200, "USD"));
        assert_eq!(row.url, "https://namecheap.com");
        assert_eq!(row.cadence.to_string(), "Yearly");
        let (month, year) = (
            "A month, $1, on average",
            "A year, $12, at today\u{2019}s prices",
        );
        for figure in [month, year, "Active, 1, all active"] {
            says(ui, "Group", figure);
        }
        says(ui, "Group", "Next renewal, ");
        says(ui, "Heading", "Later, 1");
        let line = "example.com, Domain, Namecheap \u{b7} Yearly \u{b7} renews by itself, $12.00, \
                    $1.00 a month";
        says(ui, "Button", line);

        // Enter on its row changes it, and only what was typed.
        ui.keys("j");
        ui.press("enter");
        says(ui, "Dialog", "Edit subscription");
        ui.click("form-every");
        ui.keys("ctrl-a");
        ui.type_text("3");
        ui.click("form-unit");
        ui.click("form-unit-1");
        ui.click("form-save");
        saved(ui);
        let changed = rows(ui).remove(0);
        assert_eq!(changed.cadence.to_string(), "Every 3 months");
        assert_eq!((changed.next, changed.amount_minor), (row.next, 1_200));
        says(ui, "Group", "A month, $4");
        ui.keys("ctrl-z");
        ui.until("undone", |ui| ui.shows("Group", "A month, $1"));
        // Esc closes the page.
        ui.keys("escape");
        lacks(ui, "Region", PAGE);
    })
    .await;
}

/// A renewal becomes an expense once, however quickly it is pressed, and Undo takes both back.
#[sqlx::test(migrations = "../../migrations")]
async fn a_renewal_is_recorded_once_and_taken_back(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        add(ui, "Hosting", "20", -3);
        says(ui, "Heading", "Late, 1");
        says(ui, "Button", "Hosting, Domain, Yearly");
        let due = rows(ui)[0].next;
        ui.double_click("subscription-renewed-Hosting");
        says(ui, "Alert", "Hosting is paid until");
        // The second press falls on the row, whose button is gone by then.
        let dialog = ui.nodes().into_iter().find(|(role, _)| role == "Dialog");
        assert_eq!(dialog, None);
        saved(ui);
        let row = rows(ui).remove(0);
        assert_eq!(row.renewed, Some(due));
        assert!(row.next > due.plus(360) && row.next < due.plus(370));
        says(ui, "Heading", "Later, 1");
        assert!(ui.maybe_bounds("subscription-renewed-Hosting").is_none());

        ui.click("subscriptions-budget");
        ui.until("the expense", |ui| {
            ui.shows("Button", "Subscriptions, $20.00, ")
        });
        ui.click("budget-subscriptions");
        says(ui, "Region", PAGE);
        ui.keys("ctrl-z");
        ui.until("late again", |ui| ui.shows("Heading", "Late, 1"));
        saved(ui);
        assert_eq!(rows(ui)[0].next, due);
        ui.keys("ctrl-shift-b");
        ui.until("no expense", |ui| ui.shows("Label", "No expenses yet"));
    })
    .await;
}

/// The menu pauses, resumes, cancels, archives and restores; the kind and the order narrow and
/// sort the list.
#[sqlx::test(migrations = "../../migrations")]
async fn subscriptions_are_paused_archived_sorted_and_filtered(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        add(ui, "Beta mail", "24", 10);
        add(ui, "Alpha site", "12", 20);
        says(ui, "Heading", "Due in 30 days, 2");
        let order = |ui: &mut Ui| {
            let (alpha, beta) = (
                ui.bounds("subscription-Alpha site").top(),
                ui.bounds("subscription-Beta mail").top(),
            );
            alpha < beta
        };
        assert!(!order(ui), "the next to renew first");
        ui.click("subscriptions-sort");
        ui.click("page-menu-1");
        assert!(order(ui), "by name");
        ui.click("subscriptions-sort");
        ui.click("page-menu-2");
        assert!(!order(ui), "the dearest first");

        // Edit, Renewed, Pause, Cancelled, Archive.
        ui.click("subscription-more-Beta mail");
        ui.click("page-menu-2");
        says(ui, "Alert", "Beta mail is paused.");
        says(ui, "Heading", "Paused and cancelled, 1");
        says(ui, "Group", "A year, $12");
        says(ui, "Group", "Active, 1, 1 paused or cancelled");
        ui.right_click("subscription-Beta mail");
        ui.click("page-menu-1");
        says(ui, "Alert", "Beta mail is active again.");
        ui.click("subscription-more-Beta mail");
        ui.click("page-menu-4");
        says(ui, "Alert", "Archived Beta mail.");
        assert!(ui.maybe_bounds("subscription-Beta mail").is_none());
        ui.click("subscriptions-archived");
        says(ui, "Heading", "Archived, 1");
        ui.click("subscription-more-Beta mail");
        ui.click("page-menu-0");
        says(ui, "Alert", "Restored Beta mail.");
        says(ui, "Heading", "Due in 30 days, 2");

        // Both are domains, so no email shows.
        ui.click("subscriptions-kind");
        ui.click("page-menu-4");
        says(ui, "Label", "No subscription is of this kind.");
        ui.click("subscriptions-kind");
        ui.click("page-menu-1");
        says(ui, "Heading", "Due in 30 days, 2");
        saved(ui);
    })
    .await;
}

/// Without finance access nothing tells of them: not the sidebar, not the page, not the form.
#[sqlx::test(migrations = "../../migrations")]
async fn a_member_without_finance_access_sees_no_subscription(pool: PgPool) {
    let world = World::start(pool).await;
    let bob = world.member("member").await;
    let (owners, bobs) = (world.token(world.owner).await, world.token(bob).await);
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &owners);
            list_with(ui, &["Fix login"]);
            add(ui, "Hidden hosting", "31", 5);
        }
        runtime.block_on(world.join_projects(bob, "member"));
        let ui = &mut Ui::open(server, workspace, bob, &bobs);
        ui.until("the tasks", |ui| ui.shows("ListItem", "Fix login"));
        assert_eq!(rows(ui), []);
        assert!(ui.maybe_bounds("tree-Website-subscriptions").is_none());
        ui.keys("g n");
        says(
            ui,
            "Label",
            "Subscriptions are for people with finance access",
        );
        ui.keys("g shift-n");
        says(ui, "Alert", super::super::WHY);
        lacks(ui, "Dialog", "");
        let told = |(_, label): &(String, String)| label.contains("Hidden") || label.contains('$');
        assert!(!ui.nodes().iter().any(told), "{:#?}", ui.nodes());
    })
    .await
    .unwrap();
}

/// A reminder that the server wrote, `before` days ahead.
async fn remind(world: &World, id: SubscriptionId, due: Day) {
    let mut tx = world.pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('app.workspace_id', $1, true)")
        .bind(world.workspace.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO notifications (id, workspace_id, user_id, kind, subscription_id, renews_on, \
         days_before) VALUES ($1, $2, $3, 'renewal', $4, DATE '1970-01-01' + $5::integer, 3)",
    )
    .bind(uuid::Uuid::now_v7())
    .bind(world.workspace.as_uuid())
    .bind(world.owner.as_uuid())
    .bind(id.as_uuid())
    .bind(due.days())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

/// The reminder stands in the Inbox without an amount, and opens the page on its row.
#[sqlx::test(migrations = "../../migrations")]
async fn a_reminder_opens_its_subscription(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || {
        let row = {
            let ui = &mut Ui::open(server, workspace, owner, &token);
            list_with(ui, &["Fix login"]);
            add(ui, "Mail plan", "31", 3);
            rows(ui).remove(0)
        };
        runtime.block_on(remind(&world, row.id, row.next));
        let ui = &mut Ui::open(server, workspace, owner, &token);
        ui.until("the tasks", |ui| ui.shows("ListItem", "Fix login"));
        ui.keys("g i");
        let day = date_text(row.next, today());
        ui.until("the reminder", |ui| {
            ui.nodes()
                .iter()
                .any(|(_, label)| label.contains(&format!("Mail plan renews on {day}")))
        });
        assert!(!ui.nodes().iter().any(|(_, label)| label.contains("31.00")));
        ui.click("inbox-go-to-message");
        says(ui, "Region", PAGE);
        assert!(ui.focused().starts_with("Mail plan, "), "{}", ui.focused());
        let unread = |ui: &mut Ui| {
            (ui.root)
                .read_with(&ui.app, |root, _| root.engine().model().unread())
                .unwrap()
        };
        assert_eq!(unread(ui), 0);
    })
    .await
    .unwrap();
}

/// Draws the page and the form in a window that is never shown, light and dark, into the folder
/// `SUBSCRIPTION_PICTURES` names. By hand: it needs a graphics card.
#[sqlx::test(migrations = "../../migrations")]
#[ignore = "by hand: draws pictures for people to look at"]
async fn pictures(pool: PgPool) {
    let world = World::start(pool).await;
    let token = world.token(world.owner).await;
    let (server, workspace, owner) = (world.server, world.workspace, world.owner);
    let folder = std::path::PathBuf::from(std::env::var("SUBSCRIPTION_PICTURES").unwrap());
    tokio::task::spawn_blocking(move || {
        {
            let ui = &mut Ui::open(server, workspace, owner, &token);
            list_with(ui, &["Fix login"]);
            for (name, price, days) in [
                ("loomis.example", "14", -2),
                ("Cloudinary Plus", "1068", 9),
                ("Hetzner server", "190", 24),
                ("Figma for the team", "540", 130),
                ("Old mail", "60", 200),
            ] {
                add(ui, name, price, days);
            }
            let old = rows(ui)
                .iter()
                .find(|row| row.name == "Old mail")
                .unwrap()
                .id;
            let _ = ui.root.update(&mut ui.app, |this, _, cx| {
                this.turn_subscription(old, SubscriptionState::Paused, cx);
            });
            saved(ui);
        }
        draw(
            format!("http://{server}"),
            (workspace, owner, token),
            folder,
        );
    })
    .await
    .unwrap();
}

fn draw(
    server: String,
    (workspace, user, token): (domain::WorkspaceId, domain::UserId, String),
    folder: std::path::PathBuf,
) {
    use gpui_kit::{Bounds, WindowBounds, WindowOptions, gpui, point, size};
    let cache = std::env::temp_dir().join(format!("loomis-app-{}.sqlite", uuid::Uuid::now_v7()));
    let config = client::Config {
        server,
        workspace,
        user,
        token,
    };
    let engine = client::Engine::start(config, client::Cache::open(&cache).unwrap()).unwrap();
    let prefs = client::Prefs::open(&client::prefs_path(&cache)).unwrap();
    let application = gpui_kit::application().with_assets(crate::theme::Assets);
    application.run(move |cx: &mut gpui::App| {
        crate::theme::init(cx);
        crate::theme::load_fonts(cx).unwrap();
        cx.spawn(async move |cx| {
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(860.)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                show: false,
                focus: false,
                ..WindowOptions::default()
            };
            let names = ("Acme".into(), "Ada Lovelace".into());
            let window = cx
                .open_window(options, move |window, cx| {
                    cx.new(|cx| Workspace::new(engine, prefs, names.0, names.1, window, cx))
                })
                .await
                .unwrap();
            // Pictures of the end of each motion.
            cx.update(|cx| cx.set_reduce_motion(true));
            let pause = async |cx: &mut gpui::AsyncApp, frames: u32| {
                for _ in 0..frames {
                    let _ = cx.update_window(window.into(), |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                    let wait = std::time::Duration::from_millis(30);
                    cx.background_executor().timer(wait).await;
                }
            };
            for look in [crate::theme::Look::Light, crate::theme::Look::Dark] {
                window
                    .update(cx, |_, window, cx| crate::theme::choose(look, window, cx))
                    .unwrap();
                pause(cx, 60).await;
                window.update(cx, Workspace::open_subscriptions).unwrap();
                pause(cx, 50).await;
                let save = |cx: &mut gpui::AsyncApp, name: &str| {
                    let file = folder.join(format!("{name}-{look:?}.png"));
                    cx.update_window(window.into(), |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                        window.render_to_image().unwrap().save(file).unwrap();
                    })
                    .unwrap();
                };
                save(cx, "page");
                window.update(cx, Workspace::add_subscription).unwrap();
                pause(cx, 50).await;
                save(cx, "form");
                window.update(cx, Workspace::close_form).unwrap();
                pause(cx, 30).await;
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
