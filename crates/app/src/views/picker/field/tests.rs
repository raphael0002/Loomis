use std::{cell::RefCell, rc::Rc};

use gpui::{Modifiers, TestAppContext};

use super::*;

/// The x empties the field, says so and keeps the keyboard there; Enter alone clears no error.
#[gpui::test]
fn a_date_that_may_be_left_out_is_cleared(cx: &mut TestAppContext) {
    cx.update(|cx| {
        theme::init(cx);
        crate::views::bind_keys(cx);
    });
    let (field, cx) = cx.add_window_view(|window, cx| {
        let input = cx.new(|cx| InputState::new(window, cx).default_value("Dec 24"));
        DayField::new(("day", "Day"), input, Rc::new(|_| true), window, cx).clearable()
    });
    let said = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&said);
    cx.update(|_, cx| {
        cx.subscribe(&field, move |_, event: &DayEvent, _| {
            heard.borrow_mut().push(match event {
                DayEvent::Picked => "picked",
                DayEvent::Enter => "enter",
            });
        })
        .detach();
    });
    cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
    cx.run_until_parked();

    cx.simulate_input("x");
    cx.simulate_keystrokes("enter");
    assert_eq!(*said.borrow(), ["enter"]);
    field.update(cx, |field, cx| field.mark_wrong(true, cx));
    cx.simulate_keystrokes("enter");
    assert!(
        field.read_with(cx, |field, _| field.wrong),
        "nothing changed"
    );

    cx.run_until_parked();
    let at = cx.debug_bounds("day-clear").unwrap();
    assert!(at.size.width >= gpui::px(28.));
    cx.simulate_click(at.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(*said.borrow(), ["enter", "picked"]);
    field.read_with(cx, |field, cx| {
        assert_eq!(field.input.read(cx).value(), "");
        assert!(!field.wrong && !field.is_open());
    });
    assert!(cx.update(|window, cx| field.focus_handle(cx).is_focused(window)));
    assert!(
        cx.debug_bounds("day-clear").is_none(),
        "nothing is left to clear"
    );
}
