use std::{cell::RefCell, rc::Rc};

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::*;

/// 11, 0 and 3 emoji: two rows, nothing at all, and one row.
fn three() -> Vec<Row> {
    rows(&[("A", 11), ("B", 0), ("C", 3)])
}

#[test]
fn an_empty_section_has_no_title() {
    let cells = |first, count| Row::Cells { first, count };
    let expected = [
        Row::Title("A"),
        cells(0, 9),
        cells(9, 2),
        Row::Title("C"),
        cells(11, 3),
    ];
    assert_eq!(three(), expected);
    assert_eq!(row_of(&three(), 10), Some(2));
    assert_eq!(row_of(&three(), 14), None);
    assert_eq!(rows(&[]), []);
}

#[test]
fn up_and_down_keep_the_column_and_step_over_titles() {
    let rows = three();
    assert_eq!(beside(&rows, 1, true), 10);
    assert_eq!(beside(&rows, 8, true), 10, "the row below is shorter");
    assert_eq!(beside(&rows, 10, true), 12, "over the title");
    assert_eq!(beside(&rows, 13, true), 13, "nothing is below");
    assert_eq!(beside(&rows, 12, false), 10);
    assert_eq!(beside(&rows, 3, false), 3, "nothing is above");
    assert_eq!(beside(&[], 0, true), 0);
}

/// What the picker said, in words.
type Said = Rc<RefCell<Vec<String>>>;

fn open(cx: &mut TestAppContext) -> (Entity<EmojiPicker>, Said, &mut VisualTestContext) {
    cx.update(|cx| {
        theme::init(cx);
        crate::views::bind_keys(cx);
    });
    let often = ["👍", "🎉", "🚀"].map(str::to_owned);
    let (picker, cx) =
        cx.add_window_view(|window, cx| EmojiPicker::new(&often, Tone::None, window, cx));
    let said = Said::default();
    cx.update(|_, cx| {
        let heard = Rc::clone(&said);
        cx.subscribe(&picker, move |_, picked: &Picked, _| {
            let more = if picked.more { " and more" } else { "" };
            heard.borrow_mut().push(format!("{}{more}", picked.glyph));
        })
        .detach();
        let heard = Rc::clone(&said);
        cx.subscribe(&picker, move |_, _: &Closed, _| {
            heard.borrow_mut().push("closed".to_owned());
        })
        .detach();
        let heard = Rc::clone(&said);
        cx.subscribe(&picker, move |_, tone: &ToneSet, _| {
            heard.borrow_mut().push(format!("{:?}", tone.0));
        })
        .detach();
    });
    cx.run_until_parked();
    (picker, said, cx)
}

fn press(name: &'static str, held: Modifiers, cx: &mut VisualTestContext) {
    let at = cx.debug_bounds(name).unwrap().center();
    cx.simulate_click(at, held);
    cx.run_until_parked();
}

#[gpui::test]
fn the_keyboard_searches_moves_and_picks(cx: &mut TestAppContext) {
    let (picker, said, cx) = open(cx);
    cx.simulate_keystrokes("enter right shift-enter left enter");
    assert_eq!(*said.borrow(), ["👍", "🎉 and more", "👍"]);
    cx.simulate_keystrokes("down up");
    assert_eq!(picker.read_with(cx, |picker, _| picker.active), 0);
    said.borrow_mut().clear();
    cx.simulate_input("rocket");
    cx.simulate_keystrokes("enter");
    assert_eq!(*said.borrow(), ["🚀"]);
    cx.simulate_input("zzz");
    cx.simulate_keystrokes("down right enter escape");
    assert_eq!(
        *said.borrow(),
        ["🚀", "closed"],
        "nothing found, nothing picked"
    );
}

#[gpui::test]
fn the_pointer_picks_a_group_a_tone_and_an_emoji(cx: &mut TestAppContext) {
    let (picker, said, cx) = open(cx);
    press("emoji-Dark skin tone", Modifiers::none(), cx);
    press("emoji-0", Modifiers::none(), cx);
    press("emoji-1", Modifiers::shift(), cx);
    assert_eq!(*said.borrow(), ["Dark", "👍🏿", "🎉 and more"]);
    press("emoji-Food and drink", Modifiers::none(), cx);
    let (active, top) = picker.read_with(cx, |picker, _| {
        let name = picker.shown[picker.active].name.clone();
        (name, picker.group_on_top())
    });
    assert_eq!((active, top), ("grapes".into(), Some("Food and drink")));
    // By the wheel too, and back.
    let at = cx.debug_bounds("emoji-grid").unwrap().center();
    let mut roll = |by: f32| {
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(by))),
            ..Default::default()
        });
        cx.run_until_parked();
        picker.read_with(cx, |picker, _| picker.group_on_top())
    };
    assert_eq!(roll(-20. * CELL), Some("Travel and places"));
    assert_eq!(roll(1_000. * CELL), Some(OFTEN));
}

#[gpui::test]
fn only_the_rows_in_view_are_drawn(cx: &mut TestAppContext) {
    let (picker, _, cx) = open(cx);
    let all = picker.read_with(cx, |picker, _| picker.shown.len());
    assert!(all > 1_000, "{all}");
    assert!(cx.debug_bounds("emoji-20").is_some());
    assert!(cx.debug_bounds("emoji-1000").is_none());
}

#[gpui::test]
fn the_search_keeps_the_keyboard_whatever_is_pressed(cx: &mut TestAppContext) {
    let (_, said, cx) = open(cx);
    press("emoji-Dark skin tone", Modifiers::none(), cx);
    cx.simulate_keystrokes("right enter");
    assert_eq!(*said.borrow(), ["Dark", "🎉"], "after a tone");
    said.borrow_mut().clear();
    cx.simulate_keystrokes("right left shift-enter shift-enter");
    assert_eq!(
        *said.borrow(),
        ["🎉 and more"; 2],
        "Enter stays where it was"
    );
    said.borrow_mut().clear();
    press("emoji-2", Modifiers::shift(), cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        *said.borrow(),
        ["🚀 and more", "🎉"],
        "after Shift and a click, which moved no pointer"
    );
    said.borrow_mut().clear();
    let corner = cx.debug_bounds("emoji-picker").unwrap().origin;
    let blank = corner + gpui::point(px(4.), px(4.));
    cx.simulate_click(blank, Modifiers::none());
    cx.simulate_input("grapes");
    cx.simulate_keystrokes("enter");
    assert_eq!(*said.borrow(), ["🍇"], "after a click beside everything");
}
