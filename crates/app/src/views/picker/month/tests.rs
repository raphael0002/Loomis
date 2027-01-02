use std::{cell::RefCell, rc::Rc};

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::*;

fn day(year: i32, month: u32, date: u32) -> Day {
    Day::from_ymd(year, month, date).unwrap()
}

fn press(cx: &mut VisualTestContext, name: &'static str) {
    cx.run_until_parked();
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"));
    cx.simulate_click(at.center(), Modifiers::default());
    cx.run_until_parked();
}

/// The title leads to the months and theirs to the years; a pick, Enter and Esc lead back, and
/// the month keeps its height all the while.
#[gpui::test]
fn a_far_day_is_reached_by_its_year_and_month(cx: &mut TestAppContext) {
    cx.update(|cx| {
        theme::init(cx);
        crate::views::bind_keys(cx);
    });
    let (month, cx) =
        cx.add_window_view(|_, cx| Month::new(Some(day(2027, 1, 31)), Rc::new(|_| true), cx));
    let taken = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&taken);
    cx.update(|_, cx| {
        cx.subscribe(&month, move |_, took: &Took, _| {
            heard.borrow_mut().push(took.0);
        })
        .detach();
    });
    let now = |cx: &mut VisualTestContext| month.read_with(cx, |m, _| (m.level, m.cursor));
    cx.run_until_parked();
    let tall = cx.debug_bounds("days").unwrap().size.height;

    press(cx, "month-title");
    press(cx, "month-title");
    assert_eq!(cx.debug_bounds("days").unwrap().size.height, tall);
    press(cx, "pick-2028");
    assert_eq!(now(cx), (Level::Months, day(2028, 1, 31)));
    assert_eq!(cx.debug_bounds("days").unwrap().size.height, tall);
    press(cx, "pick-Feb");
    assert_eq!(now(cx), (Level::Days, day(2028, 2, 29)));
    assert!(taken.borrow().is_empty(), "only a day is an answer");

    press(cx, "month-title");
    cx.simulate_keystrokes("right down");
    assert_eq!(now(cx), (Level::Months, day(2028, 6, 29)));
    cx.simulate_keystrokes("pagedown");
    press(cx, "month-title");
    cx.simulate_keystrokes("left up");
    assert_eq!(now(cx), (Level::Years, day(2025, 6, 29)));
    cx.dispatch_action(Dismiss);
    assert_eq!(now(cx).0, Level::Months);
    cx.simulate_keystrokes("enter");
    assert_eq!(now(cx).0, Level::Days);
    cx.simulate_keystrokes("enter");
    assert_eq!(*taken.borrow(), [day(2025, 6, 29)]);
}
