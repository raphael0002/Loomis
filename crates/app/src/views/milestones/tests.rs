use domain::{MilestoneId, MilestoneKind};
use sqlx::PgPool;

use super::super::tests::{list_with, with_owner};
use crate::tests::Ui;

const PAGE: &str = "Milestones and releases";

fn saved(ui: &mut Ui) {
    ui.until("saved", |ui| ui.pending() == 0);
}

/// Opens the menu of `name`, which shows its details first.
fn more(ui: &mut Ui, name: &str) {
    ui.click(&format!("planned-{name}"));
    ui.click(&format!("planned-more-{name}"));
}

/// The page explains itself, makes a milestone with a date, takes tasks and counts them.
#[sqlx::test(migrations = "../../migrations")]
async fn a_milestone_is_made_and_filled_on_its_page(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.click("tree-Website-milestones");
        assert!(ui.shows("Region", PAGE), "{:#?}", ui.nodes());
        assert!(ui.shows("Label", "No milestones yet"), "{:#?}", ui.nodes());

        ui.click("milestones-first");
        assert!(ui.shows("Dialog", "New milestone"), "{:#?}", ui.nodes());
        assert_eq!(ui.focused(), "Name");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Give it a name."), "{:#?}", ui.nodes());
        ui.type_text("Beta ready");
        ui.keys("tab");
        ui.type_text("Friends can try it");
        ui.keys("tab");
        ui.type_text("2030-01-15");
        ui.click("planned-save");
        saved(ui);
        assert!(!ui.shows("Dialog", ""), "{:#?}", ui.nodes());
        let card = "Beta ready. No tasks yet. Jan 15, 2030";
        assert!(ui.shows("Button", card), "{:#?}", ui.nodes());

        // It shows already: its tasks are the next thing to add.
        let add = ui
            .nodes()
            .into_iter()
            .any(|node| format!("{node:?}").contains("Add tasks to Beta ready"));
        assert!(add, "{:#?}", ui.nodes());
        more(ui, "Beta ready");
        ui.click("page-menu-0");
        assert!(
            ui.shows("ListBox", "Tasks in Beta ready"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("login");
        ui.keys("enter");
        ui.keys("escape");
        saved(ui);
        assert!(
            ui.shows("Button", "Beta ready. 0 of 1 task done"),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "WEB-1 Fix login"), "{:#?}", ui.nodes());

        ui.click("planned-task-WEB-1");
        assert!(
            ui.shows("Button", "Milestone: Beta ready"),
            "{:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("Button", "Release: No release"),
            "{:#?}",
            ui.nodes()
        );
        // Esc closes the task, then the page.
        ui.keys("escape");
        assert!(ui.shows("Region", PAGE), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(!ui.shows("Region", PAGE), "{:#?}", ui.nodes());
    })
    .await;
}

/// A changed one keeps what was not touched; a removed one asks first and comes back with Undo.
#[sqlx::test(migrations = "../../migrations")]
async fn a_milestone_is_changed_and_removed(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-m");
        ui.type_text("Beta");
        ui.keys("enter");
        saved(ui);
        ui.keys("g e");
        assert!(
            ui.shows("Button", "Beta. 0 of 1 task done. No date"),
            "{:#?}",
            ui.nodes()
        );

        more(ui, "Beta");
        ui.click("page-menu-1");
        assert!(ui.shows("Dialog", "Edit milestone"), "{:#?}", ui.nodes());
        ui.keys("ctrl-a");
        ui.type_text("Gamma");
        ui.keys("enter");
        saved(ui);
        assert!(
            ui.shows("Button", "Gamma. 0 of 1 task done. No date"),
            "{:#?}",
            ui.nodes()
        );

        more(ui, "Gamma");
        ui.click("page-menu-2");
        assert!(ui.shows("Dialog", "Remove Gamma?"), "{:#?}", ui.nodes());
        ui.keys("escape");
        assert!(ui.shows("Button", "Gamma"), "kept");
        more(ui, "Gamma");
        ui.click("page-menu-2");
        ui.confirm();
        saved(ui);
        assert!(ui.shows("Label", "No milestones yet"), "{:#?}", ui.nodes());
        ui.keys("ctrl-z");
        saved(ui);
        assert!(
            ui.shows("Button", "Gamma. 0 of 1 task done"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

/// A release goes out once somebody says so, and its unfinished tasks go where they say.
#[sqlx::test(migrations = "../../migrations")]
async fn a_release_ships_and_its_unfinished_tasks_move(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login", "Write docs"]);
        ui.keys("j shift-v");
        assert!(ui.shows("ListBox", "Release"), "{:#?}", ui.nodes());
        ui.type_text("1.0");
        ui.keys("enter");
        saved(ui);
        ui.keys("j shift-v");
        ui.type_text("1.1");
        ui.keys("enter");
        saved(ui);

        ui.keys("g e");
        ui.click("milestones-tab-releases");
        assert!(
            ui.shows("Button", "1.0. 0 of 1 task done"),
            "{:#?}",
            ui.nodes()
        );
        more(ui, "1.0");
        ui.click("page-menu-2");
        assert!(
            ui.shows("ListBox", "Where does the unfinished task go"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("Move it to 1.1");
        ui.keys("enter");
        saved(ui);
        assert!(ui.shows("Heading", "Released, 1"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Button", "1.0. No tasks. Released "),
            "{:#?}",
            ui.nodes()
        );
        assert!(
            ui.shows("Button", "1.1. 0 of 2 tasks done"),
            "{:#?}",
            ui.nodes()
        );

        // One step back undoes the whole of it.
        ui.keys("ctrl-z");
        saved(ui);
        assert!(!ui.shows("Heading", "Released"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Button", "1.0. 0 of 1 task done"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

/// A new task takes its due date and goes into a milestone and a release as it is made.
#[sqlx::test(migrations = "../../migrations")]
async fn a_new_task_goes_into_a_release_at_once(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-v");
        ui.type_text("1.0");
        ui.keys("enter");
        saved(ui);

        ui.keys("c");
        ui.type_text("Write docs");
        ui.click("new-issue-due");
        ui.type_text("someday");
        ui.keys("enter");
        assert!(ui.shows("Alert", "Pick a day"), "{:#?}", ui.nodes());
        ui.keys("ctrl-a");
        ui.type_text("2030-01-15");
        assert!(!ui.shows("Button", "Milestone "), "the project has none");
        assert!(!ui.shows("Alert", "Pick a day"), "it is put right");
        ui.keys("escape");
        assert!(
            ui.shows("Dialog", "New task"),
            "Esc closes the calendar first"
        );
        ui.click("plan-1.0");
        ui.click("submit-issue");
        saved(ui);
        assert!(!ui.shows("Dialog", "New task"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Label", "Due January 15, 2030"),
            "{:#?}",
            ui.nodes()
        );
        ui.keys("g e");
        ui.click("milestones-tab-releases");
        assert!(
            ui.shows("Button", "1.0. 0 of 2 tasks done"),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

/// Writes behind the page's back, as somebody else's change arrives.
fn tell(ui: &mut Ui, op: protocol::Op) {
    ui.root
        .read_with(&ui.app, |root, _| root.engine().mutate(op).unwrap())
        .unwrap();
    saved(ui);
}

/// Makes one with a target date, `day` in 2030 or 2020.
fn planned(ui: &mut Ui, kind: MilestoneKind, name: &str, target: &str) -> MilestoneId {
    let project = ui
        .root
        .read_with(&ui.app, |root, _| {
            let model = root.engine().model();
            model.projects().next().unwrap().id
        })
        .unwrap();
    let id = MilestoneId::from_uuid(uuid::Uuid::now_v7());
    let op = protocol::Op::CreateMilestone {
        id,
        project,
        name: name.to_owned(),
        target: Some(target.parse().unwrap()),
        sort_key: domain::SortKey::between(None, None).unwrap(),
        description: String::new(),
        kind,
    };
    tell(ui, op);
    id
}

fn change(id: MilestoneId, patch: protocol::MilestonePatch) -> protocol::Op {
    protocol::Op::UpdateMilestone { id, patch }
}

/// The names of the lines on the page, top to bottom.
fn lines(ui: &mut Ui) -> Vec<String> {
    let names = ui.nodes().into_iter();
    let names = names
        .filter(|(role, label)| role == "Button" && label.contains(". No tasks yet"))
        .map(|(_, label)| label.split('.').next().unwrap().to_owned());
    let mut names: Vec<_> = names
        .map(|name| (f32::from(ui.bounds(&format!("planned-{name}")).top()), name))
        .collect();
    names.sort_by(|a, b| a.0.total_cmp(&b.0));
    names.into_iter().map(|(_, name)| name).collect()
}

/// A long page is searched, narrowed to the late ones and sorted.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn a_long_page_is_searched_narrowed_and_sorted(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        planned(ui, MilestoneKind::Goal, "Beta", "2030-02-01");
        planned(ui, MilestoneKind::Goal, "Alpha", "2030-03-01");
        planned(ui, MilestoneKind::Goal, "Old", "2020-01-01");
        ui.keys("g e");
        assert_eq!(lines(ui), ["Old", "Beta", "Alpha"], "{:#?}", ui.nodes());

        ui.click("milestones-show-late");
        assert_eq!(lines(ui), ["Old"]);
        ui.click("milestones-show-all");

        ui.click("milestones-sort");
        ui.press("down");
        ui.press("enter");
        assert_eq!(lines(ui), ["Old", "Alpha", "Beta"], "latest first");

        ui.click("milestones-search");
        ui.type_text("bet");
        assert_eq!(lines(ui), ["Beta"]);
        ui.type_text("zzz");
        assert_eq!(lines(ui), Vec::<String>::new());
    })
    .await;
}

/// Saving sends only what was changed here, so a name somebody else gave meanwhile stays.
#[sqlx::test(migrations = "../../migrations")]
async fn two_people_change_one_milestone(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        let id = planned(ui, MilestoneKind::Goal, "Beta", "2030-02-01");
        ui.keys("g e");
        more(ui, "Beta");
        ui.click("page-menu-1");
        assert!(ui.shows("Dialog", "Edit milestone"), "{:#?}", ui.nodes());
        tell(
            ui,
            change(
                id,
                protocol::MilestonePatch {
                    name: Some("Gamma".to_owned()),
                    ..protocol::MilestonePatch::default()
                },
            ),
        );
        ui.keys("tab");
        ui.type_text("Friends can try it");
        ui.click("planned-save");
        saved(ui);
        assert!(!ui.shows("Dialog", ""), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "Gamma. "), "{:#?}", ui.nodes());

        // Gone while its dialog is open: the dialog stays, with what was typed.
        more(ui, "Gamma");
        ui.click("page-menu-1");
        tell(
            ui,
            change(
                id,
                protocol::MilestonePatch {
                    archived: Some(true),
                    ..protocol::MilestonePatch::default()
                },
            ),
        );
        ui.click("planned-save");
        assert!(ui.shows("Dialog", "Edit milestone"), "{:#?}", ui.nodes());
        assert!(
            ui.shows("Alert", "Somebody removed this milestone."),
            "{:#?}",
            ui.nodes()
        );
    })
    .await;
}

/// A picker open since before does not move tasks into a release that shipped meanwhile.
#[sqlx::test(migrations = "../../migrations")]
async fn a_release_does_not_empty_into_one_that_is_out(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-v");
        ui.type_text("1.0");
        ui.keys("enter");
        saved(ui);
        let next = planned(ui, MilestoneKind::Release, "2.0", "2030-02-01");
        ui.keys("g e");
        ui.click("milestones-tab-releases");
        more(ui, "1.0");
        ui.click("page-menu-2");
        assert!(ui.shows("ListBox", "Where does"), "{:#?}", ui.nodes());
        let patch = protocol::MilestonePatch {
            archived: Some(true),
            ..protocol::MilestonePatch::default()
        };
        tell(ui, change(next, patch));
        ui.type_text("Move it to 2.0");
        ui.keys("enter");
        assert!(
            ui.shows("Alert", "Somebody released or removed the one you picked."),
            "{:#?}",
            ui.nodes()
        );
        assert!(ui.shows("Button", "1.0. 0 of 1 task done"), "not released");
    })
    .await;
}

/// The picker of a task ticks its milestone, dates them all, and leads to the page.
#[sqlx::test(migrations = "../../migrations")]
async fn the_picker_dates_ticks_and_opens_the_page(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.click("tree-Website-milestones");
        planned(ui, MilestoneKind::Goal, "Alpha", "2020-01-15");
        planned(ui, MilestoneKind::Goal, "Beta", "2030-01-15");
        ui.click("tree-Website-board");
        ui.click("layout-List");
        ui.keys("j shift-m");
        assert!(ui.shows("ListBoxOption", "No milestone, current"));
        assert!(
            ui.shows("ListBoxOption", "Alpha, Jan 15, 2020, late"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("Beta");
        ui.keys("enter");
        saved(ui);
        ui.keys("shift-m");
        assert!(
            ui.shows("ListBoxOption", "Beta, Jan 15, 2030, current"),
            "{:#?}",
            ui.nodes()
        );
        ui.type_text("Open mile");
        ui.keys("enter");
        assert!(ui.shows("Region", PAGE), "{:#?}", ui.nodes());
        assert!(!ui.shows("ListBox", "Milestone"));
    })
    .await;
}

/// The first of the list shows beside it; a press or J shows another with its people and statuses,
/// and one that the filter hides gives way.
#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_chosen_one_shows_beside_the_list(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        ui.keys("j shift-m");
        ui.type_text("Beta");
        ui.keys("enter");
        saved(ui);
        planned(ui, MilestoneKind::Goal, "Old", "2020-01-01");
        planned(ui, MilestoneKind::Goal, "Soon", "2030-02-01");
        ui.keys("g e");
        assert!(ui.shows("Heading", "Old"), "{:#?}", ui.nodes());
        let (list, details) = (ui.bounds("planned-Old"), ui.bounds("planned-more-Old"));
        assert!(list.right() < details.left(), "{list:?} {details:?}");

        ui.click("planned-Beta");
        assert!(ui.shows("Heading", "Beta"), "{:#?}", ui.nodes());
        assert!(!ui.shows("Heading", "Old"), "{:#?}", ui.nodes());
        assert!(ui.shows("Button", "WEB-1 Fix login"), "{:#?}", ui.nodes());

        ui.keys("k");
        assert!(ui.shows("Heading", "Soon"), "{:#?}", ui.nodes());
        ui.click("milestones-show-late");
        assert!(ui.shows("Heading", "Old"), "{:#?}", ui.nodes());
        ui.click("milestones-show-all");
        assert!(ui.shows("Heading", "Soon"), "it is still the chosen one");
    })
    .await;
}

/// Hundreds of them are one list that draws only what is in view.
#[sqlx::test(migrations = "../../migrations")]
async fn hundreds_draw_only_what_is_in_view(pool: PgPool) {
    with_owner(pool, |ui| {
        list_with(ui, &["Fix login"]);
        for at in 0..200 {
            planned(
                ui,
                MilestoneKind::Goal,
                &format!("Goal {at:03}"),
                "2030-02-01",
            );
        }
        ui.keys("g e");
        let rows = ui.nodes().into_iter();
        let rows = rows
            .filter(|(role, label)| role == "Button" && label.starts_with("Goal "))
            .count();
        assert!((5..40).contains(&rows), "{rows} rows are drawn");
    })
    .await;
}
