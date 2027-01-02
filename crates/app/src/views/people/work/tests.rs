use domain::{Talk, UsualRange};

use gpui_kit::{Context, Window};

use super::{Workspace, between, days_text, percent, span, tasks, today, week_text};

use crate::{
    tests::Ui,
    views::tests::{list_with, scroll_down, with_owner},
};

#[test]
fn figures_read_as_people_say_them() {
    assert_eq!(week_text(2400), "40 hours a week");
    assert_eq!(week_text(2250), "37.5 hours a week");
    assert_eq!([span(0), span(23), span(50)], ["0 h", "23 h", "2.1 days"]);
    assert_eq!(span(24), days_text(10));
    assert_eq!(
        [tasks(0), tasks(1), tasks(3)],
        ["0 tasks", "1 task", "3 tasks"]
    );
}

#[test]
fn a_usual_range_of_one_value_says_it_once() {
    let range = |low, high| between(UsualRange { low, high }, percent);
    assert_eq!(range(80, 92), "80% – 92%");
    assert_eq!(range(80, 80), "80%");
}

#[test]
fn the_clock_map_grows_past_the_working_day() {
    let mut clock = [[0; 24]; 7];
    assert_eq!(super::person::hours_shown(&clock), (8, 19));
    clock[2][22] = 5;
    clock[5][6] = 5;
    assert_eq!(super::person::hours_shown(&clock), (6, 23));
    assert_eq!(domain::day_clock_text(0), "12:00 am");
    assert_eq!(domain::day_clock_text(12 * 60 + 5), "12:05 pm");
    assert_eq!(
        domain::day_clock_text(25 * 60 + 30),
        "1:30 am",
        "a day that ends after midnight"
    );
}

#[test]
fn those_with_no_work_are_named_and_a_note_says_what_it_saw() {
    let names = |list: &[&str]| -> Vec<String> { list.iter().map(ToString::to_string).collect() };
    let text = |list: &[&str]| super::team::quiet_text(&names(list));
    assert_eq!(text(&[]), "");
    assert!(text(&["Nisha"]).starts_with("Nisha has no time"));
    assert!(text(&["Nisha", "Kiran"]).starts_with("Nisha and Kiran have no time"));
    assert!(text(&["Asha", "Dev", "Mina"]).starts_with("Asha, Dev and Mina have"));
    assert!(text(&["Asha", "Dev", "Mina", "Om"]).starts_with("Asha, Dev and 2 others have"));

    let (what, _) = super::team::talk_text("Rohan", (4, 2400), Talk::PastAgreed { weeks: 3 });
    assert_eq!(what, "Rohan logged more than agreed in 3 of 4 weeks");
    let (what, _) = super::team::talk_text("Rohan", (4, 2400), Talk::PlannedOver { days: 1 });
    assert_eq!(what, "Rohan has more planned than 1 day holds");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_persons_many_tasks_come_in_pages(pool: sqlx::PgPool) {
    with_owner(pool, |ui| {
        let titles: Vec<_> = (1..=26).map(|at| format!("Task {at}")).collect();
        list_with(ui, &titles.iter().map(String::as_str).collect::<Vec<_>>());
        ui.until("saved", |ui| ui.pending() == 0);
        let root = ui.root;
        let log = |this: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
            let issues: Vec<_> = this.engine.model().issues().map(|issue| issue.id).collect();
            let ops = issues.into_iter().map(|issue| protocol::Op::LogTime {
                id: domain::TimeEntryId::from_uuid(uuid::Uuid::now_v7()),
                issue,
                day: today(),
                minutes: 30,
                note: String::new(),
                billable: true,
                started_ms: None,
            });
            assert!(this.send(ops.collect(), cx));
        };
        root.update(&mut ui.cx, log).unwrap();
        ui.until("saved", |ui| ui.pending() == 0);
        ui.keys("g p");
        ui.until("the people", |ui| ui.shows("ListItem", "13 h logged"));
        ui.keys("j");
        ui.press("enter");
        ui.until("the page", |ui| ui.shows("Group", "Hours each week"));
        ui.click("work-tab-work");
        assert_eq!(ui.items_in("Tasks").len(), 26);
        assert!(
            ui.shows("Status", "1 to 26 of 26 tasks"),
            "{:#?}",
            ui.nodes()
        );
        let foot = |ui: &mut Ui| {
            for _ in 0..12 {
                scroll_down(ui, "worker-tasks-columns", 400.);
            }
        };
        foot(ui);
        ui.click("worker-tasks-size-25");
        assert_eq!(ui.items_in("Tasks").len(), 25);
        foot(ui);
        ui.click("worker-tasks-next");
        assert_eq!(ui.items_in("Tasks").len(), 1);
        assert!(ui.shows("Status", "26 to 26 of 26 tasks"));
    })
    .await;
}
