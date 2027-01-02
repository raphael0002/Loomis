use domain::Day;
use protocol::{IssuePatch, Op, Set};
use sqlx::PgPool;

use super::super::super::{
    planning::today,
    tests::{list_with, with_owner},
};
use super::*;
use crate::tests::Ui;

fn plan(ui: &mut Ui, number: u32, start: Option<Day>, due: Option<Day>) {
    ui.root
        .update(&mut ui.cx, |this, _, cx| {
            let model = this.engine().model();
            let id = model.issues().find(|it| it.number == number).unwrap().id;
            drop(model);
            let patch = IssuePatch {
                start: start.map(Set::To),
                due: due.map(Set::To),
                ..Default::default()
            };
            this.edit(vec![Op::UpdateIssue { id, patch }], cx);
        })
        .unwrap();
    ui.until("saved", |ui| ui.pending() == 0);
    ui.frame();
}

fn choose(ui: &mut Ui, name: &str) {
    ui.click("dates");
    let nodes = ui.nodes();
    let mut rows = nodes.iter().filter(|(role, _)| role == "MenuItem");
    let at = rows.position(|(_, label)| label.starts_with(name));
    let at = at.unwrap_or_else(|| panic!("no {name}: {nodes:#?}"));
    ui.click(&format!("dates-{at}"));
}

/// Three tasks: one due today, one that runs until the week after next, and one next month.
fn three(ui: &mut Ui) {
    list_with(ui, &["Fix login", "Write docs", "Ship it"]);
    ui.keys("escape");
    let today = today();
    plan(ui, 1, None, Some(today));
    plan(ui, 2, Some(today), Some(today.plus(14)));
    let later = Period::holding(Every::Month, today).next().last();
    plan(ui, 3, None, Some(later));
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_list_shows_one_week_or_month_and_walks_on(pool: PgPool) {
    with_owner(pool, |ui| {
        three(ui);
        assert_eq!(ui.items_in("Tasks").len(), 3);
        choose(ui, "This week");
        assert_eq!(ui.items_in("Tasks").len(), 1, "{:#?}", ui.nodes());
        choose(ui, "Start to due");
        assert_eq!(ui.items_in("Tasks").len(), 3, "all of them have begun");
        choose(ui, "Due date");
        assert!(ui.shows("Button", "Dates: This week"), "{:#?}", ui.nodes());

        ui.click("dates-on");
        assert!(ui.shows("Button", "Dates: Next week"), "{:#?}", ui.nodes());
        ui.click("dates-on");
        assert!(ui.items_in("Tasks")[0].contains("Write docs"));
        ui.click("dates-back");
        ui.click("dates-back");
        assert!(ui.items_in("Tasks")[0].contains("Fix login"));

        choose(ui, "Next month");
        assert!(ui.items_in("Tasks").iter().any(|it| it.contains("Ship it")));

        // Shift+F shows everything again.
        ui.keys("shift-f");
        assert_eq!(ui.items_in("Tasks").len(), 3);
        assert!(ui.shows("Button", "Dates: all"), "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_board_shows_the_same_week_and_an_empty_one_says_so(pool: PgPool) {
    with_owner(pool, |ui| {
        three(ui);
        choose(ui, "This week");
        ui.keys("ctrl-b");
        assert_eq!(ui.items_in("Todo"), ["WEB-1 Fix login"]);
        ui.keys("ctrl-b");
        choose(ui, "Last week");
        assert_eq!(ui.items_in("Tasks"), [""; 0]);
        assert!(ui.shows("Label", "No tasks last week"), "{:#?}", ui.nodes());
        // By the day they were made, all three are of this week.
        choose(ui, "This week");
        choose(ui, "Date created");
        assert_eq!(ui.items_in("Tasks").len(), 3, "{:#?}", ui.nodes());
    })
    .await;
}

#[sqlx::test(migrations = "../../migrations")]
#[cfg_attr(
    not(debug_assertions),
    ignore = "element bounds are recorded in debug builds only"
)]
async fn the_dates_menu_works_by_keyboard(pool: PgPool) {
    with_owner(pool, |ui| {
        three(ui);
        ui.click("dates");
        assert!(ui.focused().starts_with("All dates"), "{}", ui.focused());
        ui.keys("down");
        assert!(ui.focused().starts_with("This week"), "{}", ui.focused());
        ui.keys("escape");
        assert!(!ui.shows("Menu", "Show tasks of"), "{:#?}", ui.nodes());
        assert!(ui.focused().starts_with("Dates"), "{}", ui.focused());
        ui.click("dates");
        ui.keys("down");
        ui.press("enter");
        assert_eq!(ui.items_in("Tasks").len(), 1, "{:#?}", ui.nodes());
    })
    .await;
}

#[test]
fn a_period_reads_as_people_say_it() {
    let today = Day::from_ymd(2026, 12, 30).unwrap();
    let week = Period::holding(Every::Week, today);
    assert_eq!(days_text(week, today), "Dec 28 – Jan 3, 2027");
    assert_eq!(near_name(week, today), Some("This week"));
    assert_eq!(near_name(week.next(), today), Some("Next week"));
    assert_eq!(near_name(week.next().next(), today), None);
    let month = Period::holding(Every::Month, today);
    assert_eq!(days_text(month.next(), today), "January 2027");
    assert_eq!(rows(None, today).len(), 7);
    assert_eq!(rows(Some(week), today).len(), 10);
}
