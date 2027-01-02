use gpui::{Context, Modifiers, Render, TestAppContext, VisualTestContext, px as pixels};

use super::*;
use crate::theme;

const ROWS: usize = 24;

/// A dialog 300 px tall at most: a title, many rows the keyboard walks, and its buttons.
struct Sheet {
    rows: Vec<FocusHandle>,
    pressed: Option<usize>,
}

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows.iter().enumerate().map(|(at, focus)| {
            div()
                .id(at)
                .debug_selector(move || format!("row-{at}"))
                .track_focus(focus)
                .h(pixels(30.))
                .on_click(cx.listener(move |this, _, _, _| this.pressed = Some(at)))
        });
        let rows: Vec<_> = rows.collect();
        let part = |name: &'static str| {
            div()
                .debug_selector(move || name.to_owned())
                .flex_none()
                .h(pixels(40.))
        };
        div()
            .w(pixels(200.))
            .max_h(pixels(300.))
            .flex()
            .flex_col()
            .child(part("title"))
            .child(Scroller::new("list", Role::List, "Rows", gpui::white()).children(rows))
            .child(part("buttons"))
    }
}

fn sheet(cx: &mut TestAppContext) -> (gpui::Entity<Sheet>, &mut VisualTestContext) {
    cx.update(theme::init);
    let (sheet, cx) = cx.add_window_view(|_, cx| Sheet {
        rows: (0..ROWS).map(|_| cx.focus_handle()).collect(),
        pressed: None,
    });
    cx.run_until_parked();
    (sheet, cx)
}

/// The list gives way: the title and the buttons keep their height inside the dialog.
#[gpui::test]
fn a_long_list_pushes_nothing_off(cx: &mut TestAppContext) {
    let (_, cx) = sheet(cx);
    let mut bounds = |name| cx.debug_bounds(name).unwrap();
    assert_eq!(bounds("title").size.height, pixels(40.));
    assert_eq!(bounds("list").size.height, pixels(220.));
    assert_eq!(bounds("buttons").size.height, pixels(40.));
    assert_eq!(bounds("buttons").bottom(), pixels(300.));
}

/// The row the keyboard goes to is wholly in view, clear of the fade, both ways.
#[gpui::test]
fn the_row_with_the_keyboard_is_in_view(cx: &mut TestAppContext) {
    let (sheet, cx) = sheet(cx);
    let walk = (0..ROWS).chain((0..ROWS).rev());
    for at in walk {
        cx.simulate_keystrokes("down");
        cx.update(|window, cx| sheet.read(cx).rows[at].clone().focus(window, cx));
        cx.run_until_parked();
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let list = cx.debug_bounds("list").unwrap();
        let name: &'static str = format!("row-{at}").leak();
        let row = cx.debug_bounds(name).unwrap();
        let above = if at == 0 { 0. } else { FADE };
        let below = if at == ROWS - 1 { 0. } else { FADE };
        assert!(row.top() >= list.top() + pixels(above), "{at} above");
        assert!(row.bottom() <= list.bottom() - pixels(below), "{at} below");
    }
}

/// A press on a row that is half hidden is that row's, and the list stays where it was.
#[gpui::test]
fn a_press_does_not_move_the_list(cx: &mut TestAppContext) {
    let (sheet, cx) = sheet(cx);
    let row = cx.debug_bounds("row-7").unwrap();
    cx.simulate_click(
        point(row.center().x, row.top() + pixels(4.)),
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert_eq!(sheet.read_with(cx, |sheet, _| sheet.pressed), Some(7));
    assert_eq!(cx.debug_bounds("row-7").unwrap(), row);
}
